//! In-memory per-IP fixed-window rate limiter for telemetry endpoints.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use topcoat::{
    context::Cx,
    router::{
        HeaderMap, StatusCode,
        request::{client_ip, headers},
    },
};

const WINDOW_DURATION: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_hours(24);
const MAX_TRACKED_IPS: usize = 4_096;

#[derive(Clone, Copy)]
struct WindowState {
    window_start: Instant,
    count: u32,
}

/// Thread-safe in-memory per-IP fixed-window rate limiter.
#[derive(Clone)]
pub(crate) struct RateLimiter {
    limit: u32,
    window: Duration,
    entries: Arc<Mutex<HashMap<IpAddr, WindowState>>>,
}

impl RateLimiter {
    pub(crate) fn per_minute(limit: u32) -> Self {
        Self::new(limit, WINDOW_DURATION)
    }

    pub(crate) fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            window,
            entries: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Returns `true` if the request is within the rate limit, or `false` if exceeded.
    pub(crate) fn check(&self, ip: IpAddr) -> bool {
        self.check_at(ip, Instant::now())
    }

    pub(crate) fn check_at(&self, ip: IpAddr, now: Instant) -> bool {
        if self.limit == 0 {
            return false;
        }
        let Ok(mut map) = self.entries.lock() else {
            return true;
        };
        if map.len() >= MAX_TRACKED_IPS && !map.contains_key(&ip) {
            map.retain(|_, state| now.duration_since(state.window_start) < self.window);
        }
        let state = map.entry(ip).or_insert(WindowState {
            window_start: now,
            count: 0,
        });
        if now.duration_since(state.window_start) >= self.window {
            state.window_start = now;
            state.count = 0;
        }
        if state.count >= self.limit {
            return false;
        }
        state.count += 1;
        true
    }

    /// Units `ip` may still spend in its current window, for budgets counted in units
    /// (accepted samples) rather than requests.
    pub(crate) fn remaining(&self, ip: IpAddr) -> u32 {
        self.remaining_at(ip, Instant::now())
    }

    pub(crate) fn remaining_at(&self, ip: IpAddr, now: Instant) -> u32 {
        let Ok(map) = self.entries.lock() else {
            return self.limit;
        };
        map.get(&ip)
            .filter(|state| now.duration_since(state.window_start) < self.window)
            .map_or(self.limit, |state| self.limit.saturating_sub(state.count))
    }

    /// Records `units` spent by `ip`, opening a new window when the last one ended.
    pub(crate) fn spend(&self, ip: IpAddr, units: u32) {
        self.spend_at(ip, units, Instant::now());
    }

    pub(crate) fn spend_at(&self, ip: IpAddr, units: u32, now: Instant) {
        if units == 0 {
            return;
        }
        let Ok(mut map) = self.entries.lock() else {
            return;
        };
        if map.len() >= MAX_TRACKED_IPS && !map.contains_key(&ip) {
            map.retain(|_, state| now.duration_since(state.window_start) < self.window);
        }
        let state = map.entry(ip).or_insert(WindowState {
            window_start: now,
            count: 0,
        });
        if now.duration_since(state.window_start) >= self.window {
            state.window_start = now;
            state.count = 0;
        }
        state.count = state.count.saturating_add(units);
    }

    pub(crate) fn check_cx(&self, cx: &Cx) -> Result<(), (StatusCode, &'static str)> {
        if self.check(extract_client_ip(cx)) {
            Ok(())
        } else {
            Err((StatusCode::TOO_MANY_REQUESTS, "rate limit exceeded"))
        }
    }
}

/// Shared rate limiters attached to the Topcoat router context.
#[derive(Clone)]
pub(crate) struct RateLimiters {
    pub(crate) samples: RateLimiter,
    pub(crate) report: RateLimiter,
    /// Accepted samples per client IP per day. Anonymous uploads are open, so this keeps
    /// one client from filling the bounded sample store; duplicates and rejects are free.
    pub(crate) daily_samples: RateLimiter,
}

impl RateLimiters {
    pub(crate) fn new(samples_per_min: u32, report_per_min: u32, samples_per_day: u32) -> Self {
        Self {
            samples: RateLimiter::per_minute(samples_per_min),
            report: RateLimiter::per_minute(report_per_min),
            daily_samples: RateLimiter::new(samples_per_day, DAY),
        }
    }
}

fn is_trusted_proxy_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Resolves client IP from peer address and proxy headers.
/// Only trusts `X-Forwarded-For` / `X-Real-IP` when the direct peer is a private/loopback proxy.
pub(crate) fn resolve_client_ip(peer: Option<IpAddr>, hdrs: &HeaderMap) -> IpAddr {
    let peer_ip = peer.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    if !is_trusted_proxy_ip(peer_ip) {
        return peer_ip;
    }
    if let Some(xff) = hdrs.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        let parsed: Vec<IpAddr> = xff
            .split(',')
            .filter_map(|part| part.trim().parse::<IpAddr>().ok())
            .collect();
        if let Some(&client) = parsed.iter().rev().find(|&&ip| !is_trusted_proxy_ip(ip)) {
            return client;
        }
        if let Some(&last) = parsed.last() {
            return last;
        }
    }
    if let Some(ip) = hdrs
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<IpAddr>().ok())
    {
        return ip;
    }
    peer_ip
}

/// Extracts client IP from `X-Forwarded-For` / `X-Real-IP` when behind a trusted proxy,
/// falling back to the direct peer IP.
pub(crate) fn extract_client_ip(cx: &Cx) -> IpAddr {
    resolve_client_ip(client_ip(cx), headers(cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use topcoat::router::HeaderValue;

    #[test]
    fn public_peer_cannot_spoof_forwarded_headers() {
        let public_peer = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 42));
        let mut hdrs = HeaderMap::new();
        hdrs.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9"));
        hdrs.insert("x-real-ip", HeaderValue::from_static("203.0.113.10"));
        assert_eq!(resolve_client_ip(Some(public_peer), &hdrs), public_peer);
    }

    #[test]
    fn private_proxy_uses_rightmost_non_private_forwarded_ip() {
        let proxy_peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        let mut hdrs = HeaderMap::new();
        hdrs.insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.1, 203.0.113.77, 172.16.0.5"),
        );
        assert_eq!(
            resolve_client_ip(Some(proxy_peer), &hdrs),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 77))
        );
    }

    proptest! {
        #[test]
        fn rate_limiter_enforces_exact_window_bound(
            limit in 1_u32..=25,
            extra in 1_u32..=10,
            octet in 1_u8..=250,
        ) {
            let limiter = RateLimiter::new(limit, Duration::from_secs(60));
            let ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, octet));
            let start = Instant::now();
            for _ in 0..limit {
                prop_assert!(limiter.check_at(ip, start));
            }
            for _ in 0..extra {
                prop_assert!(!limiter.check_at(ip, start + Duration::from_secs(30)));
            }
            // Window resets after duration elapses.
            prop_assert!(limiter.check_at(ip, start + Duration::from_secs(61)));
        }
    }
}
