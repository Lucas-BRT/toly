use crate::{QuotaServer, UsageError, wait};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::num::NonZeroU32;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use toly_providers::process::Caller;

/// Maximum time for the entire quota exchange.
const DEADLINE: Duration = Duration::from_secs(10);
/// Maximum accepted JSON-RPC frame size.
const MAX_FRAME: usize = 1024 * 1024;
/// Maximum number of HTTP-like header lines accepted in one framed JSON-RPC message.
const MAX_HEADER_LINES: usize = 16;
const INITIALIZE_ID: u64 = 1;
const QUOTA_ID: u64 = 2;

pub(crate) fn read_quota(
    command: Command,
    server: QuotaServer,
    caller: &dyn Caller,
) -> Result<Value, UsageError> {
    read_quota_series(command, server, caller, NonZeroU32::MIN, |_, _| Ok(()))
}

/// Reads consecutive quota replies from one initialized process. The normal probe requests one.
pub(crate) fn read_quota_series(
    mut command: Command,
    server: QuotaServer,
    caller: &dyn Caller,
    samples: NonZeroU32,
    mut sample: impl FnMut(&Value, Duration) -> Result<(), UsageError>,
) -> Result<Value, UsageError> {
    let last_id = QUOTA_ID + u64::from(samples.get() - 1);
    let framed = server == QuotaServer::CopilotServer;
    if framed {
        command.args(["--server", "--stdio"]);
    } else {
        command.args(["app-server", "--listen", "stdio://"]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(UsageError::step("failed to start quota server"))?;
    let mut reader_handle = None;
    let result = (|| {
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| UsageError::unusable("quota server stdin unavailable"))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| UsageError::unusable("quota server stdout unavailable"))?;
        let (sender, receiver) = channel();
        reader_handle = Some(std::thread::spawn(move || {
            let mut reader = BufReader::new(output);
            loop {
                match read_frame(&mut reader, framed) {
                    Ok(value) if value.get("id").is_none() => {}
                    Ok(value) => {
                        let done = value["id"] == last_id;
                        if sender.send(Ok(value)).is_err() || done {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                }
            }
        }));

        let start = Instant::now();
        if !framed {
            send(
                &mut input,
                &json!({"id": INITIALIZE_ID, "method": "initialize",
                "params": {"clientInfo": {"name": "toly", "version": env!("CARGO_PKG_VERSION")}}}),
                framed,
            )?;
            receive(&receiver, INITIALIZE_ID, start, caller)?;
            send(&mut input, &json!({"method": "initialized"}), framed)?;
        }
        let method = if framed {
            "account.getQuota"
        } else {
            "account/rateLimits/read"
        };
        let mut value = Value::Null;
        let mut requested_at = start;
        for id in QUOTA_ID..=last_id {
            let request = if framed {
                json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {}})
            } else {
                json!({"id": id, "method": method})
            };
            send(&mut input, &request, framed)?;
            value = receive(&receiver, id, requested_at, caller)?;
            sample(&value, requested_at.elapsed())?;
            requested_at = Instant::now();
        }
        Ok(value)
    })();
    let _ = child.kill();
    child
        .wait()
        .map_err(UsageError::step("failed to reap quota server"))?;
    if let Some(handle) = reader_handle {
        let _ = handle.join();
    }
    result
}

fn send(input: &mut impl Write, value: &Value, framed: bool) -> Result<(), UsageError> {
    let body = serde_json::to_vec(value)?;
    if framed {
        write!(input, "Content-Length: {}\r\n\r\n", body.len())?;
    }
    input.write_all(&body)?;
    if !framed {
        input.write_all(b"\n")?;
    }
    input.flush()?;
    Ok(())
}

fn receive(
    receiver: &Receiver<Result<Value, UsageError>>,
    id: u64,
    start: Instant,
    caller: &dyn Caller,
) -> Result<Value, UsageError> {
    loop {
        let remaining = DEADLINE
            .checked_sub(start.elapsed())
            .ok_or_else(|| UsageError::unusable("quota server did not respond before deadline"))?;
        let reply = wait::receive(receiver, remaining, "quota server request", caller)?.map_err(
            |source| UsageError::NoAnswer {
                waiting: "quota server did not respond",
                source,
            },
        )??;
        if reply["id"] == id {
            if reply.get("error").is_some() {
                return Err(UsageError::unusable("quota RPC request failed"));
            }
            return reply
                .get("result")
                .cloned()
                .ok_or_else(|| UsageError::unusable("quota RPC result missing"));
        }
    }
}

/// The body of one frame, which has to be JSON.
fn parse_frame(body: &[u8]) -> Result<Value, UsageError> {
    serde_json::from_slice(body).map_err(|source| UsageError::InvalidJson {
        what: "invalid quota JSON",
        source,
    })
}

fn read_frame(reader: &mut impl BufRead, framed: bool) -> Result<Value, UsageError> {
    if !framed {
        let mut line = Vec::new();
        if reader
            .take(MAX_FRAME as u64 + 1)
            .read_until(b'\n', &mut line)?
            == 0
            || line.len() > MAX_FRAME
        {
            return Err(UsageError::unusable(
                "quota server closed stdout or exceeded the frame limit",
            ));
        }
        return parse_frame(&line);
    }

    let mut content_length: Option<usize> = None;
    let mut header = String::new();
    for _ in 0..MAX_HEADER_LINES {
        header.clear();
        let read = reader.take(MAX_FRAME as u64).read_line(&mut header)?;
        if read == 0 {
            return Err(UsageError::unusable(
                "quota server closed stdout before completing headers",
            ));
        }
        let trimmed = header.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            let length = content_length.ok_or_else(|| {
                UsageError::unusable("missing Content-Length in quota RPC header")
            })?;
            if length > MAX_FRAME {
                return Err(UsageError::unusable(
                    "quota RPC frame exceeds maximum allowed size",
                ));
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body)?;
            return parse_frame(&body);
        }
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(UsageError::FrameLength)?,
            );
        }
    }
    Err(UsageError::unusable(
        "too many header lines in quota RPC frame",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn a_broken_frame_names_every_cause() {
        for (wire, framed, expected) in [
            (
                "",
                false,
                "quota server closed stdout or exceeded the frame limit",
            ),
            (
                "nope\n",
                false,
                "invalid quota JSON: expected ident at line 1 column 2",
            ),
            ("\r\n", true, "missing Content-Length in quota RPC header"),
            (
                "Content-Length: x\r\n\r\n",
                true,
                "invalid Content-Length value: invalid digit found in string",
            ),
        ] {
            let error = read_frame(&mut Cursor::new(wire), framed).expect_err(wire);
            assert_eq!(format!("{:#}", anyhow::Error::from(error)), expected);
        }
    }

    #[test]
    fn a_quota_server_that_cannot_start_names_the_cause() {
        let error = read_quota(
            Command::new("/nonexistent/quota-server"),
            QuotaServer::CodexAppServer,
            &crate::tests::Silent,
        )
        .expect_err("no server");

        assert_eq!(
            format!("{:#}", anyhow::Error::from(error)),
            "failed to start quota server: No such file or directory (os error 2)"
        );
    }

    #[cfg(unix)]
    #[test]
    fn reads_successive_quota_requests_after_one_codex_initialization() {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            r#"
                IFS= read -r request && case "$request" in *'"method":"initialize"'*) ;; *) exit 1;; esac
                printf '%s\n' '{"id":1,"result":{}}'
                IFS= read -r request && case "$request" in *'"method":"initialized"'*) ;; *) exit 1;; esac
                for id in 2 3; do
                    IFS= read -r request || exit 1
                    case "$request" in *"\"id\":$id"*'"method":"account/rateLimits/read"'*) ;; *) exit 1;; esac
                    printf '{"id":%s,"result":{"sample":%s}}\n' "$id" "$id"
                done
            "#,
        ]);
        let mut replies = Vec::new();
        let last = read_quota_series(
            command,
            QuotaServer::CodexAppServer,
            &crate::tests::Silent,
            NonZeroU32::new(2).expect("two samples"),
            |value, _| {
                replies.push(value.clone());
                Ok(())
            },
        )
        .expect("both replies from one server");
        assert_eq!(replies, [json!({"sample": 2}), json!({"sample": 3})]);
        assert_eq!(last, replies[1]);
    }

    #[test]
    fn reads_framed_json_rpc_responses_including_extra_headers() {
        let expected = json!({"jsonrpc": "2.0", "id": QUOTA_ID, "result": {"quotaSnapshots": {}}});
        let body = serde_json::to_vec(&expected).unwrap();
        let mut wire = Vec::new();
        write!(
            wire,
            "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: {}\r\n\r\n",
            body.len()
        )
        .unwrap();
        wire.extend_from_slice(&body);

        let mut cursor = Cursor::new(wire);
        let parsed = read_frame(&mut cursor, true).expect("read framed");
        assert_eq!(parsed, expected);
    }
}
