'use strict';
const inDraft = () =>
  ['Add account', 'Edit account', 'Chain editor', 'Options', 'Import', 'Welcome'].includes(v.page);
const browsePages = ['Launch', 'Accounts', 'Sessions', 'Usage', 'Settings', 'Doctor'];
const screenList = [
  'Launch',
  'Accounts',
  'Account detail',
  'Sessions',
  'Usage',
  'Usage detail',
  'Options',
  'Summary',
  'Summary (rate limit)',
  'Settings',
  ...categories.filter((c) => !['Routing', 'Doctor'].includes(c)).map((c) => 'Settings / ' + c),
  'Routing',
  'Chain editor',
  'Doctor',
  'Welcome',
  'Import',
  'Add account',
  'Edit account',
  'Probe progress',
  'Menu',
  'Help',
  'Confirm remove',
];
for (const s of screenList) el('screen').add(new Option(s, s));
function reset() {
  accounts = clone(seedAccounts.slice(0, Number(el('count').value)));
  sessions = clone(sessionsSeed);
  prefs = {};
  chains = { daily: accounts.slice(0, 2).map((a) => a.id) };
  toolsList = [
    { kind: 'MCP servers', name: 'filesystem', source: 'Local stdio server', targets: ['claude', 'codex'] },
    {
      kind: 'Skills',
      name: 'code-review',
      source: '~/.local/share/toly/skills/code-review',
      targets: Object.keys(providers),
    },
  ];
  galleryBackup = null;
  probe = null;
  lastRun = null;
  usagePeriod = '7 days';
  usageGroup = 'Provider';
  const state = {
    'Cooling down': 'Cooldown',
    'Out of quota': 'Exhausted',
    'Login needed': 'Login required',
  }[el('scenario').value];
  if (state)
    accounts.filter(eligible).forEach((a) => {
      a.state = state;
      if (state !== 'Login required') {
        a.until = '10:45';
        a.windows.forEach((w) => {
          w.left = 0;
          w.reset = '10:45';
        });
      }
    });
  if (el('scenario').value === 'Paid usage') {
    accounts.forEach((a, i) => {
      a.state = i === 1 ? 'Exhausted' : 'Disabled';
    });
    accounts[1].paid = true;
    accounts[1].windows.forEach((w) => (w.left = 0));
  }
  home();
  render();
}
function switchScreen(name) {
  if (galleryBackup) {
    ({ accounts, sessions, chains } = galleryBackup);
    galleryBackup = null;
  }
  if (name === 'Welcome' || name === 'Summary (rate limit)') {
    galleryBackup = { accounts: clone(accounts), sessions: clone(sessions), chains: clone(chains) };
  }
  const a = accounts[0];
  home();
  if (name === 'Launch') return;
  if (name === 'Menu') return menu();
  if (name === 'Help') {
    render();
    return help();
  }
  if (name === 'Welcome') {
    accounts = [];
    sessions = [];
    chains = {};
    return importPage(true);
  }
  if (name === 'Import') return importPage(false);
  if (name === 'Add account') return startAdd();
  if (name === 'Options') return options();
  if (name.startsWith('Summary')) {
    const limited = name.includes('rate limit');
    if (!a) return startAdd();
    if (limited) {
      a.state = 'Cooldown';
      a.until = '10:45';
      a.windows[0] = sample('5h', 0, '10:45');
    }
    lastRun = { id: a.id, limited };
    navigate('Summary');
    return;
  }
  if (name === 'Account detail' || name === 'Confirm remove' || name === 'Edit account') {
    if (!a) return startAdd();
    navigate('Accounts');
    detail(a);
    if (name === 'Confirm remove') removeDialog(a);
    else if (name === 'Edit account') startEdit(a);
    return;
  }
  if (name.startsWith('Settings / ')) {
    navigate('Settings');
    return openCategory(name.slice(11));
  }
  if (name === 'Chain editor') {
    navigate('Routing');
    return chainEditor(Object.keys(chains)[0]);
  }
  if (name === 'Usage detail') {
    navigate('Usage');
    const rows = usageRows();
    if (rows.length) {
      const group = groupOf(rows[0]);
      navigate('Usage detail', { group, rows: rows.filter((s) => groupOf(s) === group) });
    }
    return;
  }
  if (name === 'Probe progress') return startProbe();
  navigate(name);
}
function syncSwitcher() {
  let value = v.page;
  if (overlay?.kind === 'menu') value = 'Menu';
  else if (overlay?.title === 'Keyboard help') value = 'Help';
  else if (overlay?.title.startsWith('Remove ') && v.page === 'Account detail') value = 'Confirm remove';
  else if (v.page === 'Category') value = 'Settings / ' + v.cat;
  else if (v.page === 'Summary' && lastRun?.limited) value = 'Summary (rate limit)';
  if (screenList.includes(value)) el('screen').value = value;
}
function drawPage() {
  switch (v.page) {
    case 'Launch':
      return launch();
    case 'Accounts':
      return accountsPage();
    case 'Account detail':
      return accountDetail();
    case 'Sessions':
      return sessionPage();
    case 'Options':
      return optionPage();
    case 'Usage':
      return usage();
    case 'Usage detail':
      return usageDetail();
    case 'Summary':
      return summaryPage();
    case 'Settings':
      return settingsIndex();
    case 'Category':
      return category();
    case 'Routing':
      return routing();
    case 'Chain editor':
      return chainPage();
    case 'Doctor':
      return doctor();
    case 'Welcome':
    case 'Import':
      return importer();
    case 'Add account':
    case 'Edit account':
      return addEdit();
    case 'Account filters': {
      const p = v.parent;
      [
        ['Provider', 'provider', ['All', ...Object.keys(providers)]],
        ['State', 'state', ['All', ...Object.keys(states)]],
        ['Sort', 'sort', ['Problems first', 'Account ID']],
      ].forEach(([label, k, vals], i) =>
        field(P, 1 + i * 2, Math.min(60, inner), label, p[k] || vals[0], () =>
          choose(label, p[k] || vals[0], vals, (t) => {
            p[k] = t;
            p.sel = 0;
          }),
        ),
      );
      action(P, 9, 32, 'Back to accounts', back);
      return { title: 'Accounts / Filters' };
    }
    case 'Probe progress': {
      heading(P, 1, probe?.done ? 'Probe complete' : 'Probing accounts', inner);
      (probe?.ids || []).forEach((id, i) => {
        const a = acct(id);
        put(P, 4 + i * 2, id);
        put(
          P + 22,
          4 + i * 2,
          probe.done ? (a?.state === 'Login required' ? 'Login required' : 'Checked') : 'Reading…',
          probe.done ? 'muted' : 'accent',
        );
      });
      action(P, 6 + (probe?.ids.length || 0) * 2, 36, 'Back', back);
      return { context: 'Manual quota check' };
    }
    case 'Closed':
      put(P, 2, 'Dashboard closed.', 'muted');
      action(P, 5, 35, 'Reopen Launch', home);
      return { context: 'Prototype' };
    default:
      throw Error('Unknown screen ' + v.page);
  }
}
function wrapText(text, width) {
  const lines = [];
  let line = '';
  for (let word of String(text).split(/\s+/)) {
    if (line && line.length + word.length + 1 > width) {
      lines.push(line);
      line = '';
    }
    while (word.length > width) {
      lines.push(word.slice(0, width));
      word = word.slice(width);
    }
    line += (line ? ' ' : '') + word;
  }
  if (line || !lines.length) lines.push(line);
  return lines;
}
function menu() {
  const entries = [
    ['Launch', 'run', () => navigate('Launch')],
    ['Accounts', 'accounts', () => navigate('Accounts')],
    ['Sessions', 'resume', () => navigate('Sessions')],
    ['Usage', 'telemetry', () => navigate('Usage')],
    ['Settings', 'settings', () => navigate('Settings')],
    ['Routing', 'routing', () => navigate('Routing')],
    ['Doctor', 'doctor', () => navigate('Doctor')],
    ['Run with options', 'options', () => options()],
    ['Add account', 'add', startAdd],
    ['Import logins', 'import', () => importPage(false)],
    [
      'Log in to account',
      'login',
      () =>
        sheet(
          'Log in to account',
          [],
          accounts.map((a) => [a.id, () => login(a)]),
        ),
    ],
    ['Probe accounts', 'probe', () => startProbe()],
    ['Background setup', 'setup', () => openCategory('Background')],
    ['Updates', 'update', () => openCategory('Updates')],
    ['Keyboard help', 'help', help],
    ['Quit dashboard', 'quit', () => navigate('Closed')],
    ...accounts.map((a) => [a.id, providers[a.provider] + ' ' + a.provider, () => detail(a)]),
  ];
  overlay = { kind: 'menu', title: 'Menu', text: '', cursor: 0, sel: 0, offset: 0, entries, lines: [] };
}
function help() {
  sheet(
    'Keyboard help',
    [
      v.page,
      '',
      '↑ ↓  /  Tab       Move selection',
      'Enter             Activate selected row',
      ...Object.entries(keys).map(([k, item]) => k.padEnd(18) + item.label),
      '',
      ...(inDraft()
        ? []
        : [
            '/                 Search Menu',
            '1–6               Launch, Accounts, Sessions, Usage, Settings, Doctor',
          ]),
      'Esc               Back or cancel edit',
      '?                 Help',
      'q  /  Ctrl-C      Quit dashboard',
      'Home / End        First / last row',
      'PgUp / PgDn       Scroll one page',
      '',
      'Editors accept digits, spaces, / and ? as text.',
      'F6                Focus prototype controls',
    ],
    [['Close', () => {}]],
    { kind: 'help', offset: 0 },
  );
}
function menuItems(o) {
  const q = o.text.trim().toLowerCase().replace(/^\//, '');
  return o.entries
    .filter(([label, alias]) => (label + ' ' + alias).toLowerCase().includes(q))
    .map(([label, alias, fn]) => [
      acct(label) ? label.padEnd(25) + providers[acct(label).provider] : label,
      fn,
    ]);
}
function modalAccept() {
  const o = overlay;
  if (!o) return;
  if (o.kind === 'text') {
    overlay = null;
    o.commit(o.text);
    return;
  }
  const item = (o.kind === 'menu' ? menuItems(o) : o.items)[o.sel];
  if (item) {
    overlay = null;
    item[1]();
  }
}
function drawOverlay() {
  const o = overlay;
  for (const row of frame.rows)
    if (row) for (let i = 0; i < row.length; i++) if (row[i]) row[i] = [row[i][0], 'line'];
  const w = Math.min(W - 8, W === 200 ? 84 : 70),
    cw = w - 6;
  const isInput = ['menu', 'text'].includes(o.kind),
    lines = (o.lines || []).flatMap((s) => wrapText(s, cw));
  const items = o.kind === 'menu' ? menuItems(o) : o.items || [];
  const fixed = 7 + (isInput ? 2 : 0),
    max = H - 4 - fixed;
  let intro = lines,
    visibleItems = items,
    first = 0;
  if (o.kind === 'help' || lines.length >= max) {
    const room = Math.max(1, max - 2);
    o.offset = Math.min(o.offset || 0, Math.max(0, lines.length - room));
    intro = lines.slice(o.offset, o.offset + room);
  }
  const cap = Math.max(1, Math.min(o.kind === 'menu' ? 9 : Infinity, max - intro.length));
  if (items.length > cap) {
    first = Math.max(0, Math.min(o.sel - cap + 1, items.length - cap));
    visibleItems = items.slice(first, first + cap);
  }
  const h = fixed + intro.length + Math.max(visibleItems.length, o.kind === 'menu' ? 1 : 0);
  const x = Math.floor((W - w) / 2),
    y = Math.floor((H - h) / 2),
    lx = x + 3;
  // The overlay owns input. The underlying page keeps its selection and scroll.
  frame.targets = [];
  for (let r = 0; r < h; r++) frame.put(x, y + r, ' '.repeat(w));
  frame.put(x, y, '╭' + '─'.repeat(w - 2) + '╮', 'line');
  frame.put(x, y + h - 1, '╰' + '─'.repeat(w - 2) + '╯', 'line');
  for (let r = 1; r < h - 1; r++) {
    frame.put(x, y + r, '│', 'line');
    frame.put(x + w - 1, y + r, '│', 'line');
  }
  frame.put(lx, y + 1, o.title, 'strong');
  if (o.kind === 'menu' && items.length > cap) {
    const range = first + 1 + '–' + (first + visibleItems.length) + ' / ' + items.length;
    frame.put(x + w - 3 - range.length, y + 1, range, 'muted');
  }
  let r = y + 3;
  for (const s of intro) frame.put(lx, r++, s, 'muted');
  if (isInput) {
    const prompt = o.kind === 'menu' ? '/ ' : '› ',
      available = cw - prompt.length - 1,
      from = Math.max(0, o.cursor - available);
    const str =
      o.text.slice(from, from + available + 1) ||
      (o.kind === 'menu' ? ' Search destinations, accounts and actions' : '');
    frame.put(lx, r, prompt, 'accent');
    frame.put(lx + 2, r, str.padEnd(available + 1), 'selected');
    frame.put(lx + 2 + o.cursor - from, r, o.text[o.cursor] || ' ', 'primary');
    frame.hit(lx + 2, r, available + 1, () => {});
    r += 2;
  }
  for (const [i, [label]] of visibleItems.entries()) {
    const idx = first + i,
      sel = o.sel === idx;
    frame.put(lx, r, ((sel ? '› ' : '  ') + cut(label, cw - 2)).padEnd(cw), sel ? 'selected strong' : '');
    frame.hit(lx, r++, cw, () => {
      o.sel = idx;
      modalAccept();
    });
  }
  if (o.kind === 'menu' && !items.length) frame.put(lx, r, 'No matches', 'muted');
  const hints =
    o.kind === 'help'
      ? '↑↓ Scroll   Esc Close'
      : o.kind === 'text'
        ? 'Enter Accept   Esc Cancel'
        : '↑↓ Choose   Enter Select   Esc Cancel';
  frame.put(lx, y + h - 2, hints, 'accent');
  if (o.kind !== 'help') {
    const ix = hints.indexOf('Enter');
    frame.hit(lx + ix, y + h - 2, o.kind === 'text' ? 12 : 12, modalAccept);
  }
  const ex = hints.indexOf('Esc');
  frame.hit(lx + ex, y + h - 2, hints.length - ex, () => {
    overlay = null;
  });
}
function typeKey(o, e) {
  const key = e.key,
    ctrl = e.ctrlKey || e.metaKey;
  const update = (prefix, suffix) => {
    o.text = prefix + suffix;
    o.cursor = prefix.length;
    if (o.kind === 'menu') o.sel = 0;
  };
  if (key === 'ArrowLeft') o.cursor = Math.max(0, o.cursor - 1);
  else if (key === 'ArrowRight') o.cursor = Math.min(o.text.length, o.cursor + 1);
  else if (key === 'Home' || (ctrl && key === 'a')) o.cursor = 0;
  else if (key === 'End' || (ctrl && key === 'e')) o.cursor = o.text.length;
  else if (ctrl && key === 'u') update('', o.text.slice(o.cursor));
  else if (ctrl && key === 'w')
    update(o.text.slice(0, o.cursor).replace(/\S*\s*$/, ''), o.text.slice(o.cursor));
  else if (key === 'Backspace') update(o.text.slice(0, Math.max(0, o.cursor - 1)), o.text.slice(o.cursor));
  else if (key === 'Delete') update(o.text.slice(0, o.cursor), o.text.slice(o.cursor + 1));
  else if (!ctrl && key.length === 1 && key >= ' ' && key <= '~')
    update(o.text.slice(0, o.cursor) + key, o.text.slice(o.cursor));
  else return false;
  return true;
}
function modalKey(e) {
  const o = overlay,
    k = e.key,
    items = o.kind === 'menu' ? menuItems(o) : o.items || [];
  if (k === 'Escape' || (o.kind === 'help' && ['?', 'q'].includes(k))) overlay = null;
  else if (k === 'Enter') modalAccept();
  else if (o.kind === 'help' && ['ArrowDown', 'ArrowUp', 'PageDown', 'PageUp'].includes(k))
    o.offset = Math.max(0, o.offset + { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[k]);
  else if (k === 'ArrowDown' || k === 'ArrowUp' || k === 'Tab') {
    const up = k === 'ArrowUp' || (k === 'Tab' && e.shiftKey);
    o.sel = Math.max(0, Math.min(items.length - 1, o.sel + (up ? -1 : 1)));
  } else if (['text', 'menu'].includes(o.kind)) typeKey(o, e);
  else if (o.lines?.length && ['PageUp', 'PageDown'].includes(k))
    o.offset = Math.max(0, (o.offset || 0) + (k === 'PageDown' ? 6 : -6));
}
function handleKey(e) {
  const k = e.key;
  if (e.altKey || e.metaKey) return false;
  if (overlay) {
    modalKey(e);
    return true;
  }
  const draftPage = inDraft();
  const active = buttons[v.sel];
  v.manualScroll = false;
  if (e.ctrlKey && k.toLowerCase() === 'g') {
    keys['Ctrl-G']?.fn();
    return true;
  }
  if (e.ctrlKey && k === 'c') {
    navigate('Closed');
    return true;
  }
  if (e.ctrlKey) return false;
  if (k === 'Escape') {
    if (v.page === 'Launch' && active?.id) v.sel = 0;
    else back();
  } else if (k === 'Enter') active?.fn();
  else if (k === ' ') {
    if (active?.check) active.fn();
  } else if (k === '?') help();
  else if (!draftPage && k === '/') menu();
  else if (!draftPage && /^[1-6]$/.test(k)) jump(browsePages[Number(k) - 1]);
  else if (!draftPage && k === 'q') navigate('Closed');
  else if (k === 'Tab' && v.page === 'Launch' && !isCompact()) {
    if (active?.id) v.sel = 0;
    else keys.Tab.fn();
  } else if (k === 'Tab' && keys.Tab) keys.Tab.fn(e.shiftKey ? -1 : 1);
  else if (k === 'Tab') {
    const d = e.shiftKey ? -1 : 1;
    v.sel = Math.max(0, Math.min(buttons.length - 1, v.sel + d));
  } else if (k === 'ArrowDown' || k === 'ArrowUp') {
    // Up/Down stay in the current column; Left/Right change column.
    const cur = buttons[v.sel];
    const d = k === 'ArrowUp' ? -1 : 1;
    if (!cur) v.sel = 0;
    else {
      const same = buttons
        .map((b, i) => ({ b, i }))
        .filter(({ b }) => b.x < cur.x + cur.w && cur.x < b.x + b.w && (d > 0 ? b.y > cur.y : b.y < cur.y))
        .sort((p, q) => d * (p.b.y - q.b.y));
      if (same.length) v.sel = same[0].i;
    }
  } else if ((k === 'ArrowLeft' || k === 'ArrowRight') && !keys[k === 'ArrowLeft' ? '←' : '→'] && buttons[v.sel]) {
    const cur = buttons[v.sel];
    const right = k === 'ArrowRight';
    const other = buttons
      .map((b, i) => ({ b, i }))
      .filter(({ b }) => (right ? b.x > cur.x + 2 : b.x < cur.x - 2))
      .sort((p, q) => Math.abs(p.b.y - cur.y) - Math.abs(q.b.y - cur.y) || Math.abs(p.b.x - cur.x) - Math.abs(q.b.x - cur.x));
    if (other.length) v.sel = other[0].i;
  } else if (k === 'End' || k === 'Home') v.sel = k === 'Home' ? 0 : Math.max(0, buttons.length - 1);
  else if (k === 'PageDown' || k === 'PageUp') {
    const delta = (H - 8) * (k === 'PageDown' ? 1 : -1);
    v.offset = Math.max(0, v.offset + delta);
    v.manualScroll = true;
    const next = buttons.findIndex((b) => b.y >= v.offset);
    if (next !== -1) v.sel = next;
  } else if (keys[k]) keys[k].fn();
  else if (k === 'ArrowLeft' && keys['←']) keys['←'].fn();
  else if (k === 'ArrowRight' && keys['→']) keys['→'].fn();
  else return false;
  return true;
}
function after(fn) {
  fn();
  render();
  term.focus({ preventScroll: true });
}
document.addEventListener('keydown', (e) => {
  if (e.key === 'F6') {
    e.preventDefault();
    if (e.target.closest('header')) term.focus();
    else el('size').focus();
    return;
  }
  if (e.target.closest('header') || e.key === 'F5' || (e.ctrlKey && e.key === 'r')) return;
  if (handleKey(e)) {
    e.preventDefault();
    render();
  }
});
function targetAt(e) {
  const box = term.getBoundingClientRect(),
    x = Math.floor(((e.clientX - box.left) * W) / box.width),
    y = Math.floor(((e.clientY - box.top) * H) / box.height);
  return frame.targets[y]?.find((b) => x >= b.x && x < b.x + b.n);
}
term.addEventListener('click', (e) => {
  const t = targetAt(e);
  if (t) after(t.fn);
  else term.focus();
});
term.addEventListener('mousemove', (e) => {
  term.style.cursor = targetAt(e) ? 'pointer' : 'default';
});
term.addEventListener(
  'wheel',
  (e) => {
    if (prefs['Mouse wheel'] === 'Off') return;
    const d = Math.sign(e.deltaY);
    if (overlay) {
      modalKey({ key: d > 0 ? 'ArrowDown' : 'ArrowUp' });
      render();
    } else if (body.rows.length > H - 7) {
      v.offset += d * 2;
      v.manualScroll = true;
      render();
    } else return;
    e.preventDefault();
  },
  { passive: false },
);
el('screen').addEventListener('change', (e) => after(() => switchScreen(e.target.value)));
el('size').addEventListener('change', () =>
  after(() => {
    if (el('size').value === '80×24' && v.page === 'Launch') v.sel = 0;
  }),
);
el('mono').addEventListener('change', () => after(() => {}));
for (const id of ['count', 'scenario']) el(id).addEventListener('change', () => after(reset));
window.addEventListener('resize', fit);
setInterval(() => {
  if (probe && !probe.done && Date.now() - probe.at > 2200) {
    completeProbe();
    render();
  } else if (
    v.page === 'Launch' &&
    !overlay &&
    ((probe && !probe.done) || el('scenario').value === 'Probing') &&
    !['Reduced', 'Off'].includes(prefs.Motion) &&
    !matchMedia('(prefers-reduced-motion: reduce)').matches
  ) {
    clockTick++;
    render();
  }
}, 250);
reset();
{
  const wanted = new URLSearchParams(location.search).get('screen');
  if (wanted && screenList.includes(wanted)) after(() => switchScreen(wanted));
}
