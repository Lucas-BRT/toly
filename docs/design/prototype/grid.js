'use strict';
const el = (id) => document.getElementById(id);
const term = el('terminal');
let W = 120,
  H = 40,
  P = 4,
  inner = 112,
  body,
  buttons,
  keys,
  frame,
  overlay = null;
let accounts = [],
  sessions = [],
  prefs = {},
  chains = {},
  clockTick = 0,
  probe = null,
  lastRun = null,
  receipt = '';
let v,
  history = [],
  galleryBackup = null,
  usagePeriod = '7 days',
  usageGroup = 'Provider';
const isCompact = () => W === 80;
const newVisit = (page, props = {}) => ({ page, sel: 0, offset: 0, ...props });
const acct = (id) => accounts.find((a) => a.id === id);
function route() {
  const chain = prefs['Default chain'];
  const members =
    chains[chain]?.map(acct).filter(Boolean) ||
    (['all-quota', 'all-priority'].includes(chain)
      ? ranked(accounts, chain === 'all-quota' ? 'most-quota' : 'priority')
      : []);
  const chained = members.find(eligible);
  if (chained) return { a: chained, why: 'First eligible member of ' + chain + '.' };
  const preferred = accounts.find(
    (a) => eligible(a) && prefs[providers[a.provider] + ' preference'] === a.id,
  );
  if (preferred) return { a: preferred, why: 'Preferred account for this project.' };
  const policy = prefs['Project policy'] || prefs['Global policy'] || 'most-quota';
  const a = ranked(accounts, policy).find(eligible);
  return {
    a: a || accounts.find((b) => b.paid) || accounts[0],
    why:
      a?.state === 'Never checked'
        ? 'Eligible account. Quota is unknown.'
        : {
            'most-quota': 'Most quota among eligible accounts.',
            priority: 'Highest priority among eligible accounts.',
            'soonest-reset': 'Earliest reset among eligible accounts.',
          }[policy],
  };
}
const recommended = () => route().a;
function ranked(list, policy = prefs['Project policy'] || 'most-quota') {
  const quota = (a) => a.windows.find((w) => w.left !== null)?.left ?? -1;
  return [...list].sort((a, b) => {
    if (policy === 'priority') return a.priority - b.priority;
    if (policy === 'soonest-reset')
      return (a.windows[0]?.reset || 'zz').localeCompare(b.windows[0]?.reset || 'zz');
    return quota(b) - quota(a);
  });
}
const cut = (s, n) => (s.length <= n ? s : s.slice(0, Math.max(0, n - 1)) + '…');
class BufferGrid {
  constructor(width) {
    this.width = width;
    this.rows = [];
    this.targets = [];
  }
  row(y) {
    return (this.rows[y] ??= Array(this.width).fill(null));
  }
  put(x, y, value, style = '') {
    if (y < 0) return;
    const r = this.row(y);
    for (const c of String(value)) {
      if (x >= this.width) break;
      if (x >= 0) r[x] = [c, style];
      x++;
    }
  }
  hit(x, y, n, fn) {
    (this.targets[y] ??= []).push({ x, n, fn });
  }
  copy(src, from, to, len) {
    for (let i = 0; i < len; i++) {
      this.rows[to + i] = src.rows[from + i]?.slice() || [];
      this.targets[to + i] = src.targets[from + i]?.slice() || [];
    }
  }
}
const put = (x, y, s, style) => body.put(x, y, s, style);
const rule = (x, y, n) => put(x, y, '─'.repeat(n), 'line');
function heading(x, y, title, w) {
  put(x, y, title, 'strong');
  const n = w - title.length - 2;
  if (n > 1) rule(x + title.length + 2, y, n);
}
function action(x, y, w, title, fn, opts = {}) {
  const idx = buttons.length,
    sel = v.sel === idx;
  const verb = opts.verb || 'Open',
    style = sel ? (opts.primary ? 'primary' : 'selected strong') : opts.style || '';
  const label = cut(title, w - 3);
  put(x, y, ((sel ? '› ' : '  ') + label).padEnd(w), style);
  buttons.push({ x, y, w, fn, verb, id: opts.id, check: opts.check });
  body.hit(x, y, w, () => {
    v.sel = idx;
    fn();
  });
  return sel;
}
function field(x, y, w, label, value, fn, opts = {}) {
  const start = Math.min(29, Math.floor(w * 0.52));
  return action(x, y, w, cut(label, start - 1).padEnd(start) + cut(String(value), w - start - 3), fn, {
    verb: 'Change',
    ...opts,
  });
}
function shortcut(key, label, fn, show = true) {
  keys[key] = { label, fn, show };
}
function navigate(page, props = {}) {
  history.push(v);
  v = newVisit(page, props);
  overlay = null;
  receipt = '';
}
function home() {
  history = [];
  v = newVisit('Launch');
  overlay = null;
  receipt = '';
}
function back() {
  if (overlay) {
    overlay = null;
    return;
  }
  if (v.page === 'Welcome') {
    home();
    return;
  }
  if (v.page === 'Summary') {
    home();
    return;
  }
  if (v.page === 'Launch' && !history.length) {
    v.sel = 0;
    v.offset = 0;
    return;
  }
  v = history.pop() || newVisit('Launch');
  receipt = '';
}
function jump(page) {
  home();
  if (page !== 'Launch') navigate(page);
}
const message = (title, lines) => sheet(title, lines, [['Back', () => {}]]);
function sheet(title, lines, items, extra = {}) {
  overlay = { kind: 'list', title, lines, items, sel: 0, offset: 0, ...extra };
}
function choose(label, current, values, commit) {
  sheet(
    label,
    [],
    values.map((val) => [val + (val === current ? '   (current)' : ''), () => commit(val)]),
    { sel: Math.max(0, values.indexOf(current)) },
  );
}
function edit(label, current, commit, hint = '') {
  overlay = {
    kind: 'text',
    title: label,
    text: current,
    cursor: current.length,
    commit,
    lines: hint ? [hint] : [],
    sel: 0,
  };
}
function confirm(title, lines, yes, commit) {
  sheet(title, lines, [
    ['Cancel', () => {}],
    [yes, commit],
  ]);
}
function drawMeter(x, y, width, val, style = 'leaf') {
  if (val == null) {
    put(x, y, 'Unknown', 'muted');
    return;
  }
  const eighth = Math.round((val * width * 8) / 100),
    full = Math.floor(eighth / 8);
  put(x, y, '─'.repeat(width), 'line');
  put(x, y, '█'.repeat(full) + ' ▏▎▍▌▋▊▉'[eighth % 8].trim(), style);
}
function hero(x, y, w, pose) {
  if (prefs.Mascot === 'Text only') {
    put(x, y, 'Armadillo: ' + pose, 'muted');
    return;
  }
  const pixels =
    pose === 'Trot'
      ? stride(
          ['Reduced', 'Off'].includes(prefs.Motion) ||
            matchMedia('(prefers-reduced-motion: reduce)').matches
            ? 1
            : clockTick,
        )
      : art[pose];
  const h = Math.round((w * 8) / 34);
  const color = (p) =>
    el('mono').checked ? (p === 'G' || p === 'O' ? 'var(--bg)' : 'var(--ink)') : pigment[p];
  for (let j = 0; j < h; j++)
    for (let i = 0; i < w; i++) {
      const col = Math.floor((i * 34) / w),
        top = pixels[Math.floor((j * 8) / h)][col],
        bottom = pixels[Math.floor(((j + 0.5) * 8) / h)][col];
      if (top === '.' && bottom === '.') continue;
      const upper = top !== '.',
        g = upper ? (bottom === top ? '█' : '▀') : '▄';
      put(
        x + i,
        y + j,
        g,
        'art|' +
          color(upper ? top : bottom) +
          '|' +
          (upper && bottom !== '.' ? color(bottom) : 'var(--bg)'),
      );
    }
}
function domFrame(grid) {
  const fragment = document.createDocumentFragment();
  for (let y = 0; y < H; y++) {
    const row = document.createElement('div');
    row.className = 'row';
    const cells = grid.rows[y] || [];
    for (let x = 0; x < W;) {
      const style = cells[x]?.[1] || '';
      let s = '';
      do {
        s += cells[x]?.[0] || ' ';
        x++;
      } while (x < W && (cells[x]?.[1] || '') === style);
      const span = document.createElement('span');
      span.textContent = s;
      span.style.width = s.length + 'ch';
      if (style.startsWith('art|')) {
        const [, fg, bg] = style.split('|');
        span.style.color = fg;
        span.style.backgroundColor = bg;
      } else span.className = style;
      row.append(span);
    }
    fragment.append(row);
  }
  term.replaceChildren(fragment);
}
function footer(target, y, items) {
  let x = P;
  for (const [key, label, fn] of items) {
    const txt = key + ' ' + label;
    if (x + txt.length > W - P) continue;
    target.put(x, y, key, 'accent strong');
    target.put(x + key.length + 1, y, label);
    target.hit(x, y, txt.length, fn);
    x += txt.length + (isCompact() ? 2 : 4);
  }
}
function render() {
  [W, H] = el('size').value.split('×').map(Number);
  P = W === 200 ? 6 : W === 120 ? 4 : 2;
  inner = W - P * 2;
  body = new BufferGrid(W);
  buttons = [];
  keys = {};
  let meta = drawPage();
  if (v.sel >= buttons.length && v.sel > 0) {
    v.sel = Math.max(0, buttons.length - 1);
    return render();
  }
  frame = new BufferGrid(W);
  // No title row: the screen starts with its content. Project and branch sit
  // at the bottom right, on the footer row.
  const ctx = '~/Projects/toly (main)';
  const top = 1,
    visible = H - top - 3 - (receipt ? 1 : 0);
  const active = buttons[v.sel];
  let offset = v.offset;
  if (active && !v.manualScroll) {
    if (active.y < offset) offset = active.y;
    if (active.y >= offset + visible) offset = active.y - visible + 1;
  }
  v.offset = Math.max(0, Math.min(offset, Math.max(0, body.rows.length - visible)));
  frame.copy(body, v.offset, top, visible);
  if (body.rows.length > visible) {
    const pos =
      v.offset + 1 + '–' + Math.min(body.rows.length, v.offset + visible) + ' / ' + body.rows.length;
    frame.put(W - P - pos.length, H - 3, pos, 'muted');
  }
  if (receipt) frame.put(P, H - 4, cut(receipt, inner), 'leaf');
  frame.put(P, H - 3, '─'.repeat(inner - (body.rows.length > visible ? 18 : 0)), 'line');
  const hints = [];
  if (active) hints.push(['Enter', active.verb, active.fn]);
  if (v.page !== 'Launch') hints.push(['Esc', 'Back', back]);
  for (const [key, entry] of Object.entries(keys)) if (entry.show) hints.push([key, entry.label, entry.fn]);
  const end = inDraft()
    ? [['?', 'Help', help]]
    : [
        ['/', 'Menu', menu],
        ['?', 'Help', help],
      ];
  const length = (h) => h[0].length + h[1].length + 1 + (isCompact() ? 2 : 4);
  while (hints.length > 1 && [...hints, ...end].reduce((n, h) => n + length(h), 0) > inner + 2) hints.pop();
  footer(frame, H - 2, [...hints, ...end]);
  const used = [...hints, ...end].reduce((n, h) => n + length(h), 0);
  if (P + used + ctx.length + 4 <= W - P) frame.put(W - P - ctx.length, H - 2, ctx, 'muted');
  if (overlay) drawOverlay();
  term.className = (el('mono').checked ? 'mono ' : '') + (prefs.Theme === 'Mata light' ? 'light' : '');
  term.style.width = W + 'ch';
  term.setAttribute(
    'aria-label',
    'Toly ' + (overlay?.title || v.page) + '. ' + (active?.verb || '') + '. Press question mark for help.',
  );
  domFrame(frame);
  syncSwitcher();
  fit();
}
function fit() {
  const available = Math.min(
    (document.documentElement.clientWidth - 12) / (W * 0.603),
    (innerHeight - el('size').closest('header').offsetHeight - 46) / (H * 1.206),
  );
  term.style.fontSize = Math.max(10, Math.min(16, Math.floor(available))) + 'px';
}
