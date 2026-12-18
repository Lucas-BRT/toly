'use strict';
function actOn(a) {
  if (!a) return startAdd();
  if (eligible(a) || a.paid) return run(a);
  if (a.state === 'Login required') return login(a);
  if (a.state === 'Probe error') return startProbe(a);
  detail(a);
}
function verbFor(a) {
  return !a
    ? 'Add account'
    : a.paid
      ? 'Review paid usage'
      : eligible(a)
        ? 'Run'
        : a.state === 'Login required'
          ? 'Log in'
          : a.state === 'Probe error'
            ? 'Retry probe'
            : 'View account';
}
function detail(a) {
  if (a) navigate('Account detail', { id: a.id, tab: 'Quota' });
}
function login(a) {
  confirm(
    'Log in to ' + a.id,
    [providers[a.provider] + ' will open its login in this profile.'],
    'Continue to login',
    () => {
      a.state = 'Never checked';
      a.age = 'Never';
      a.windows = [];
      receipt = 'Login completed for ' + a.id + '. Probe to read quota.';
    },
  );
}
function startProbe(a) {
  const ids = (a ? [a] : accounts.filter((b) => b.state !== 'Disabled')).map((b) => b.id);
  probe = { ids, at: Date.now(), done: false };
  navigate('Probe progress');
}
function completeProbe() {
  if (!probe || probe.done) return;
  for (const id of probe.ids) {
    const a = acct(id);
    if (!a) continue;
    if (['Probe error', 'Never checked'].includes(a.state)) {
      a.state = 'Ready';
      a.windows = [sample('5h', 64, '13:20'), sample('Week', 48, 'Sat 06:41')];
    }
    if (a.state !== 'Login required') a.age = 'Now';
  }
  probe.done = true;
}
function run(a, session = null, paid = false) {
  if (!a) return message('Account unavailable', ['The session owner is no longer registered.']);
  if (session?.owner && session.owner !== a.id) return;
  if (!eligible(a) && !a.paid && !paid) return actOn(a);
  if (a.paid && !paid) {
    edit(
      'Allow paid usage?',
      '',
      (s) => {
        if (s !== 'y') {
          receipt = 'Paid run cancelled.';
          return;
        }
        run(a, session, true);
      },
      'Type y and press Enter to allow charges on ' + a.id + '.',
    );
    return;
  }
  const limited = el('scenario').value === 'Rate-limited run';
  if (limited) {
    a.state = 'Cooldown';
    a.until = '10:45';
    a.age = 'Now';
    if (a.windows.length) a.windows[0] = { ...a.windows[0], left: 0, reset: a.until };
  }
  lastRun = { id: a.id, session: session?.title, limited, paid };
  history = [];
  v = newVisit('Summary');
  overlay = null;
  receipt = '';
}
function accountTable(x, y, width, list, onAccount) {
  const roomy = width >= 105,
    showAll = v.page === 'Accounts' || list.length <= 4;
  const cols = roomy ? [2, 21, 39, 59, 81, 100, 114] : [2, 16, 29, 46, 62];
  const hasAge = width >= 124;
  const header = ['Account', 'Agent', 'State', 'Window', 'Quota left', 'Reset', 'Age'];
  header.forEach((s, i) => {
    if (i < cols.length && (i !== 6 || hasAge)) put(x + cols[i], y, s, 'muted');
  });
  let row = y + 2;
  for (const a of list) {
    const activate = () => onAccount(a);
    const sel = action(x, row, width, '', activate, {
      id: a.id,
      verb: v.page === 'Launch' ? verbFor(a) : 'Details',
    });
    const paint = (i, s, sty = '', r = row) =>
      put(
        x + cols[i],
        r,
        cut(s, (cols[i + 1] ?? width) - cols[i] - 1),
        sty + (sel && r === row ? ' selected' : ''),
      );
    paint(0, a.id, sel ? 'strong' : '');
    paint(1, providers[a.provider]);
    const [mark, style] = states[a.state];
    paint(2, mark + ' ' + a.state, style);
    if (hasAge) paint(6, a.age, 'muted');
    const windows = showAll && a.windows.length ? a.windows : [a.windows[0]];
    let r = row;
    for (const w of windows) {
      const windowLabel = w?.label || '—';
      paint(
        3,
        roomy
          ? windowLabel
          : windowLabel.replace(' week', ' wk').replace('Premium requests', 'Premium req.'),
        'muted',
        r,
      );
      if (w?.left != null) {
        const n = roomy ? 10 : 4;
        drawMeter(x + cols[4], r, n, w.left, w.old ? 'muted' : w.left === 0 ? 'warn' : 'leaf');
        put(x + cols[4] + n + 1, r, ((w.old ? '~' : '') + w.left + '%').padStart(5));
      } else paint(4, w?.count || 'Unknown', 'muted', r);
      if (roomy) paint(5, w?.reset || 'Unknown', 'muted', r);
      if (r !== row) body.hit(x, r, width, activate);
      r++;
    }
    // A shared metadata line preserves resets at minimum width in the detailed list.
    if (v.page === 'Accounts' && !roomy) {
      put(
        x + 2,
        r++,
        'Checked ' +
          (a.age === 'Never' ? 'never' : a.age === 'Now' ? 'just now' : a.age + ' ago') +
          (a.windows.length ? '    Next reset ' + a.windows[0].reset : ''),
        'muted',
      );
    }
    row = r + (W === 200 && list.length > 4 && !showAll ? 2 : 1);
  }
  return row;
}
function recent(x, y, width, limit) {
  const rows = sessions.filter((s) => s.folder === 'toly' && acct(s.owner)).slice(0, limit);
  heading(x, y, 'Recent sessions', width);
  action(x + width - 8, y, 8, 'All ›', () => jump('Sessions'), { verb: 'Open', style: 'muted' });
  rows.forEach((s, i) => {
    const row = y + 3 + i * (W === 200 ? 5 : 4);
    action(x, row, width, s.title, () => run(acct(s.owner), s), { verb: 'Resume' });
    put(x + 2, row + 1, s.owner + '  ' + s.date, 'muted');
  });
}
function launch() {
  const a = recommended(),
    runnable = eligible(a),
    narrow = isCompact(),
    full = W === 200;
  const hx = P + (full ? Math.floor(inner * 0.57) : narrow ? 41 : 60),
    sw = full ? 68 : narrow ? 26 : 51;
  const pose =
    (probe && !probe.done) || el('scenario').value === 'Probing'
      ? 'Trot'
      : a?.state === 'Login required'
        ? 'Peek'
        : ['Cooldown', 'Exhausted'].includes(a?.state)
          ? 'Ball'
          : 'Ready';
  const row = full ? 3 : 1,
    gap = full ? 3 : 2;
  const title = a ? providers[a.provider] + ' on ' + a.id : 'Add your first account';
  put(P, row, cut(title, hx - P - 1), 'strong');
  // A runnable recommendation needs no explanation; only blocked states say why.
  const reason = runnable
    ? ''
    : a?.paid
      ? 'Quota exhausted. Paid usage needs consent.'
      : a?.state === 'Cooldown'
        ? 'Cooling down until ' + (a.until || '10:45') + '.'
        : a?.state === 'Exhausted'
          ? 'All measured windows are exhausted.'
          : a?.state === 'Login required'
            ? 'Sign in to restore this profile.'
            : a
              ? 'Open the account to review its state.'
              : 'Import a login or create a profile.';
  if (reason) put(P, row + 1, cut(reason, hx - P - 1), 'muted');
  const primaryY = row + (full ? 4 : 2) + (reason ? 1 : 0),
    actionW = narrow ? 36 : 44;
  action(P, primaryY, actionW, runnable ? 'Run ' + providers[a.provider] : verbFor(a), () => actOn(a), {
    primary: true,
    verb: verbFor(a),
  });
  const last = runnable && sessions.find((s) => s.owner === a.id && s.folder === 'toly');
  if (last)
    action(P, primaryY + 2, actionW, 'Continue last on ' + a.id, () => run(a, last), { verb: 'Resume' });
  action(P, primaryY + 3, actionW, 'Run with options', () => options(), { verb: 'Options' });
  if (a) hero(hx, full ? 1 : 0, sw, pose);
  const band = full ? 21 : narrow ? 10 : 14;
  if (pose === 'Trot') put(P, primaryY + 5, 'Probing quota…', 'accent');
  else if (!full && a?.windows.length && a.age !== 'Never')
    put(P, primaryY + 5, 'Checked ' + (a.age === 'Now' ? 'just now' : a.age + ' ago'), 'muted');
  if (narrow) {
    if (a?.windows[0]) {
      const w = a.windows[0];
      put(P, band, 'Quota left', 'muted');
      put(P + 13, band, w.label);
      if (w.left != null) {
        drawMeter(P + 33, band, 10, w.left);
        put(P + 45, band, w.left + '%');
      } else put(P + 33, band, w.count || 'Unknown');
    }
    action(P, band + 2, 34, 'Accounts (' + accounts.length + ')', () => navigate('Accounts'));
    action(P + 37, band + 2, 36, 'Sessions', () => navigate('Sessions'));
  } else {
    const listW = full ? Math.floor(inner * 0.68) : 76,
      rx = P + listW + (full ? 7 : 4);
    heading(P, band, 'Accounts', listW);
    accountTable(P, band + 2, listW, accounts, actOn);
    recent(rx, band, W - P - rx, full ? 4 : 3);
    shortcut('Tab', 'Choose account', () => {
      v.sel = buttons.findIndex((b) => b.id === accounts[0]?.id);
      if (v.sel < 0) v.sel = 0;
    });
  }
  shortcut('o', 'Options', () => options());
  if (last) shortcut('c', 'Continue', () => run(a, last), false);
  shortcut('a', 'Add', startAdd, false);
  shortcut('i', 'Import', () => importPage(false), false);
  shortcut('r', 'Probe', () => startProbe(), false);
  if (a?.state === 'Login required') shortcut('l', 'Log in', () => login(a), false);
  return { context: '~/Projects/toly (main)' };
}
function accountsPage() {
  const list = accounts.filter(
    (a) =>
      (!v.provider || v.provider === 'All' || a.provider === v.provider) &&
      (!v.state || v.state === 'All' || a.state === v.state),
  );
  const sort = v.sort || 'Problems first';
  list.sort((a, b) =>
    sort === 'Account ID' ? a.id.localeCompare(b.id) : Number(eligible(a)) - Number(eligible(b)),
  );
  accountTable(P, 1, inner, list, detail);
  const filter = () => navigate('Account filters', { parent: v });
  const selected = () => acct(buttons[v.sel]?.id);
  shortcut('f', 'Filters', filter);
  shortcut('a', 'Add', startAdd);
  shortcut('i', 'Import', () => importPage(false), false);
  shortcut('l', 'Log in', () => selected() && login(selected()), false);
  shortcut('r', 'Probe', () => startProbe(selected()), false);
  return { context: [v.provider, v.state, sort].filter(Boolean).join(', ') };
}
function quotaTable(a, x, y, width) {
  heading(x, y, 'Quota windows', width);
  const m = width >= 62 ? 21 : 18,
    n = width >= 62 ? 13 : 7,
    rx = x + m + n + 9;
  put(x, y + 2, 'Window', 'muted');
  put(x + m, y + 2, 'Left', 'muted');
  put(rx, y + 2, 'Reset (local)', 'muted');
  a.windows.forEach((w, i) => {
    const r = y + 4 + i * 2;
    put(x, r, w.label);
    if (w.left !== null) {
      drawMeter(x + m, r, n, w.left, w.old ? 'muted' : w.left ? 'leaf' : 'warn');
      put(x + m + n + 1, r, (w.old ? '~' : '') + w.left + '%');
    } else put(x + m, r, w.count || 'Unknown', 'muted');
    put(rx, r, w.reset, 'muted');
  });
  const end = y + 4 + 2 * a.windows.length;
  put(
    x,
    end,
    a.windows.length
      ? 'Checked ' + a.age + (a.age === 'Now' ? '' : ' ago')
      : 'No quota reading yet.',
    'muted',
  );
  return end + 2;
}
function accountDetail() {
  const a = acct(v.id) || accounts[0];
  if (!a) return emptyAccounts();
  const tab = v.tab || 'Quota',
    tabs = ['Quota', 'Sessions', 'Profile', 'Stats', ...(a.provider === 'opencode' ? ['Models'] : [])];
  const [mark, color] = states[a.state];
  const head = a.id + '   ' + providers[a.provider] + '   ';
  put(P, 1, head, 'strong');
  put(P + head.length, 1, mark + ' ' + a.state, color);
  let x = P;
  for (const t of tabs) {
    const w = t.length + 4;
    action(
      x,
      3,
      w,
      t,
      () => {
        v.tab = t;
        v.sel = tabs.indexOf(t);
      },
      { verb: 'Open', style: t === tab ? 'accent strong' : 'muted' },
    );
    x += w;
  }
  const nextTab = (d = 1) => {
    v.tab = tabs[(tabs.indexOf(v.tab || 'Quota') + d + tabs.length) % tabs.length];
    v.sel = tabs.indexOf(v.tab);
  };
  shortcut('Tab', 'Section', nextTab);
  const width = isCompact() ? inner : Math.floor(inner * 0.58),
    side = isCompact() ? P : P + width + 5;
  let end = 8;
  if (tab === 'Quota') end = quotaTable(a, P, 7, width);
  else if (tab === 'Sessions') {
    heading(P, 7, 'Conversations', width);
    const list = sessions.filter((s) => s.owner === a.id);
    list.forEach((s, i) => action(P, 9 + i * 2, width, s.title, () => run(a, s), { verb: 'Resume' }));
    end = 11 + list.length * 2;
    if (!list.length) put(P, 9, 'No recorded sessions.', 'muted');
  } else if (tab === 'Profile') {
    [
      'Profile   ~/.local/share/toly/profiles/' + a.id,
      'Agent     ' + providers[a.provider],
      'Priority  ' + a.priority,
      'Label     ' + (a.label || 'None'),
      'Login     ' + (a.state === 'Login required' ? 'Required' : 'Profile present'),
      'Sharing   Config sync ' + (prefs['Config sync'] || 'On'),
    ].forEach((s, i) => put(P, 7 + i * 2, s));
    end = 20;
  } else if (tab === 'Stats') {
    const rows = sessions.filter((s) => s.owner === a.id);
    put(P, 7, 'Recorded sessions    ' + rows.length);
    put(P, 9, 'Tokens               ' + compactNumber(rows.reduce((n, s) => n + s.tokens, 0)));
    action(P, 12, 35, 'Open usage for ' + a.id, () => navigate('Usage', { id: a.id }));
    end = 15;
  } else {
    put(P, 7, 'Connected models', 'strong');
    put(P, 9, 'OpenCode Go, default');
    put(P, 11, 'Free requests: 18 / 50 used');
    end = 14;
  }
  let r = isCompact() ? end : 7;
  const aw = isCompact() ? inner : W - P - side;
  heading(side, r, 'Account actions', aw);
  r += 2;
  const actions = [
    [
      eligible(a) ? 'Run on ' + a.id : 'Inspect availability',
      () => (eligible(a) ? run(a) : message(a.state, [availability(a)])),
    ],
    ['Run with options', () => options(a)],
    ['Probe quota', () => startProbe(a)],
    ['Log in', () => login(a)],
    ['Edit account', () => startEdit(a)],
    [
      a.state === 'Disabled' ? 'Enable account' : 'Pause account',
      () => {
        if (a.state === 'Disabled') {
          a.state = a.prior || 'Never checked';
        } else {
          a.prior = a.state;
          a.state = 'Disabled';
        }
      },
    ],
    ['Remove account', () => removeDialog(a)],
  ];
  for (const [label, fn] of actions) action(side, r++, Math.min(aw, 46), label, fn);
  shortcut('e', 'Edit', () => startEdit(a), false);
  shortcut('o', 'Options', () => options(a), false);
  shortcut('x', 'Remove', () => removeDialog(a), false);
  shortcut('l', 'Log in', () => login(a), false);
  shortcut('r', 'Probe', () => startProbe(a), false);

  return { title: 'Accounts / ' + a.id, context: 'Isolated profile' };
}
function availability(a) {
  return (
    {
      Cooldown: 'Next eligible at ' + (a.until || '10:45') + ' local time.',
      Exhausted: 'No measured quota remains. See the next window reset.',
      'Login required': 'Open Log in for this profile.',
      'Probe error': 'Last probe timed out. Retry to refresh the cached reading.',
      Disabled: 'Enable this account to include it in routing.',
    }[a.state] || 'Available for an explicit run.'
  );
}
function emptyAccounts() {
  action(P, 2, 40, 'Add account', startAdd);
  return {};
}
function sessionPage() {
  const list = sessions.filter(
    (s) =>
      acct(s.owner) &&
      (!v.id || s.owner === v.id) &&
      (!v.provider || s.provider === v.provider || acct(s.owner)?.provider === v.provider) &&
      (v.all || s.folder === 'toly') &&
      (s.title + ' ' + s.owner).toLowerCase().includes((v.find || '').toLowerCase()),
  );
  const find = () =>
    edit('Find a session', v.find || '', (q) => {
      v.find = q;
      v.sel = 0;
    });
  let y = -2;
  const shown = list.slice(0, v.more ? 100 : Math.max(4, Math.floor((H - 12) / 2)));
  v.closed ??= {};
  for (const folder of new Set(shown.map((s) => s.folder))) {
    y += 3;
    action(
      P,
      y,
      inner,
      (v.closed[folder] ? '▸ ' : '▾ ') + '~/Projects/' + folder,
      () => {
        v.closed[folder] = !v.closed[folder];
      },
      { verb: 'Toggle folder' },
    );
    if (!v.closed[folder])
      for (const s of shown.filter((item) => item.folder === folder)) {
        y += 2;
        const pick = () => run(acct(s.owner), s);
        action(P + 2, y, inner - 2, s.title, pick, { verb: 'Resume' });
        put(P + Math.floor(inner * 0.54), y, s.owner, 'muted');
        put(W - P - 10, y, s.date, 'muted');
      }
  }
  if (!list.length) {
    put(P, 1, 'No matching sessions.', 'muted');
    y = 1;
  }
  if (list.length > shown.length) {
    y += 2;
    action(P + 2, y, inner - 2, (list.length - shown.length) + ' more', () => {
      v.more = true;
    }, { verb: 'Load', style: 'muted' });
  }
  if (!v.all) {
    const others = new Map();
    for (const s of sessions) if (s.folder !== 'toly' && acct(s.owner)) others.set(s.folder, (others.get(s.folder) || 0) + 1);
    for (const [folder, n] of others) {
      y += 3;
      action(P, y, inner, '▸ ~/Projects/' + folder + '   ' + n, () => {
        v.all = true;
        v.closed = {};
      }, { verb: 'Expand', style: 'muted' });
      y -= 1;
    }
  }
  shortcut('f', 'Find', find);
  shortcut('a', 'All folders', () => {
    v.all = !v.all;
  });
  shortcut('p', 'Provider', () =>
    choose('Agent', v.provider || 'All', ['All', ...Object.keys(providers)], (p) => {
      v.provider = p === 'All' ? null : p;
      v.sel = 0;
    }),
  );
  shortcut('u', 'Account', () =>
    choose('Account', v.id || 'All', ['All', ...accounts.map((a) => a.id)], (id) => {
      v.id = id === 'All' ? null : id;
      v.sel = 0;
    }),
  );
  shortcut(
    'c',
    'Clear scope',
    () => {
      v.id = null;
      v.provider = null;
      v.find = '';
    },
    false,
  );
  shortcut(
    'm',
    'More',
    () => {
      v.more = true;
    },
    false,
  );
  shortcut(
    'r',
    'Reload',
    () => {
      receipt = 'Sessions refreshed just now.';
    },
    false,
  );
  return {
    context: [v.id, v.find, v.all ? 'All folders' : '~/Projects/toly', 'Cached']
      .filter(Boolean)
      .join(', '),
  };
}
function options(a) {
  navigate('Options', {
    form: {
      Agent: a?.provider || recommended()?.provider || 'claude',
      Target: a?.id || 'Automatic',
      Model: 'Default',
      Policy: prefs['Project policy'] || 'most-quota',
      Arguments: '',
      'Require measured quota': false,
    },
  });
}
function resolveOption(f) {
  let list = accounts.filter((a) => a.provider === f.Agent);
  if (chains[f.Target]) list = chains[f.Target].map(acct).filter(Boolean);
  else if (f.Target === 'all-priority' || f.Target === 'all-quota')
    list = ranked(accounts, f.Target === 'all-quota' ? 'most-quota' : 'priority');
  else if (f.Target !== 'Automatic') list = accounts.filter((a) => a.id === f.Target);
  if (f['Require measured quota'])
    list = list.filter((a) =>
      a.windows.some(
        (w) =>
          w.left > 0 && (f.Model === 'Default' || w.label.toLowerCase().includes(f.Model.toLowerCase())),
      ),
    );
  if (f.Model !== 'Default')
    list = list.filter((a) =>
      a.windows.some((w) => w.left > 0 && w.label.toLowerCase().includes(f.Model.toLowerCase())),
    );
  return (f.Target === 'Automatic' ? ranked(list, f.Policy) : list).find(eligible);
}
function optionPage() {
  const f = v.form,
    a = resolveOption(f),
    width = isCompact() ? inner : Math.floor(inner * 0.51);
  const reason =
    f.Target === 'Automatic'
      ? 'Selected by ' + f.Policy + ' for ' + providers[f.Agent] + '.'
      : 'Selected by explicit target ' + f.Target + '.';
  put(P, 1, a ? providers[a.provider] + ' on ' + a.id : 'No eligible account', 'strong');
  if (!a) put(P, 2, 'Change the target or quota requirement.', 'muted');
  let y = 4;
  for (const [k, val] of Object.entries(f)) {
    function modify() {
      if (k === 'Arguments') edit(k, val, (t) => (f[k] = t));
      else if (typeof val === 'boolean') f[k] = !val;
      else {
        const vals = {
          Agent: Object.keys(providers),
          Target: [
            'Automatic',
            ...accounts.filter((a) => a.provider === f.Agent).map((a) => a.id),
            ...Object.keys(chains),
            'all-priority',
            'all-quota',
          ],
          Model: ['Default', ...(f.Agent === 'agy' ? ['Gemini', 'Claude+GPT'] : [])],
          Policy: policies,
        };
        choose(k, val, vals[k], (t) => {
          f[k] = t;
          if (k === 'Agent') {
            f.Target = 'Automatic';
            f.Model = 'Default';
          }
        });
      }
    }
    field(P, y, width, k, typeof val === 'boolean' ? (val ? '[x]' : '[ ]') : val || 'None', modify, {
      check: typeof val === 'boolean',
    });
    y += 2;
  }
  const command =
    'toly run ' +
    f.Agent +
    (acct(f.Target) ? ' --account ' + f.Target : f.Target !== 'Automatic' ? ' --chain ' + f.Target : '') +
    (f.Model !== 'Default' ? ' --model ' + f.Model : '') +
    ' --policy ' +
    f.Policy +
    (f['Require measured quota'] ? ' --require-quota' : '') +
    (f.Arguments ? ' -- ' + f.Arguments : '');
  const why = () =>
    message('Why and command', [
      reason,
      ...accounts
        .filter((b) => b.id !== a?.id)
        .map((b) => b.id + ': ' + (eligible(b) ? 'Outside target or lower rank' : b.state)),
      command,
    ]);
  const launch = () => {
    if (!a) return message('No eligible account', ['Change the target or probe quota.']);
    if (f['Require measured quota'] && el('scenario').value === 'Paid usage')
      return message('Measured quota required', ['Paid usage is unavailable for this request.']);
    if (f.Arguments && a.provider !== f.Agent)
      return confirm(
        'Launch without forwarded arguments?',
        [
          providers[a.provider] + ' was selected by ' + f.Target + '.',
          'Arguments for ' + providers[f.Agent] + ': ' + f.Arguments,
        ],
        'Run without arguments',
        () => run(a),
      );
    run(a);
  };
  action(P, y + 1, width, a ? 'Run ' + providers[a.provider] : 'Run', launch, { verb: 'Run', primary: true, style: 'accent strong' });
  shortcut('w', 'Why', why, false);
  if (!isCompact()) {
    const x = P + width + 5,
      w = W - P - x;
    heading(x, 4, 'Command', w);
    wrapText(command, w).forEach((s, i) => put(x, 7 + i, s, 'muted'));
  }
  shortcut('Ctrl-G', 'Run', launch);
  return { title: 'Run options', context: 'This run only' };
}
function summaryPage() {
  const a = acct(lastRun?.id) || accounts[0];
  if (!a) return emptyAccounts();
  const limited = lastRun?.limited;
  put(P, 1, limited ? '◐  Rate limited' : '●  Run completed', limited ? 'warn strong' : 'leaf strong');
  const who = providers[a.provider] + ' on ' + a.id;
  put(P, 3, who, 'strong');
  put(
    P + who.length + 4,
    3,
    (limited ? 'Exit 1' : 'Exit 0') + '   ' + (limited ? '4m 12s' : '18m 42s'),
    'muted',
  );
  if (limited) {
    put(P, 5, 'Account cooling down until ' + (a.until || '10:45') + '.');
    const next = route().a;
    put(
      P,
      6,
      eligible(next)
        ? 'Next automatic run: ' + providers[next.provider] + ' on ' + next.id
        : 'No eligible account for the next run.',
      'muted',
    );
  }
  if (lastRun?.session) put(P, limited ? 7 : 5, 'Resumed: ' + lastRun.session, 'muted');
  const base = limited ? 9 : lastRun?.session ? 7 : 6;
  action(P, base, 38, 'Back to Launch', home, { verb: 'Back to Launch', primary: true });
  action(
    P,
    base + 2,
    38,
    'Run again',
    () => {
      const next = recommended();
      if (limited || next?.id !== a.id) home();
      else run(a);
    },
    { verb: 'Run again' },
  );
  action(P, base + 3, 38, limited ? 'View cooldown' : 'View account', () => detail(a));
  quotaTable(
    a,
    isCompact() ? P : P + Math.floor(inner * 0.55),
    isCompact() ? 18 : 1,
    isCompact() ? inner : Math.floor(inner * 0.45),
  );
  return { context: 'After run' };
}
const groupNames = ['Provider', 'Account', 'Model', 'Day', 'Month', 'Mode'];
function usageRows() {
  const days = { Today: 1, '7 days': 7, '30 days': 30, All: Infinity }[usagePeriod];
  return sessions.filter((s) => s.days < days && (!v.id || v.id === s.owner));
}
function groupOf(s) {
  return {
    Provider: providers[acct(s.owner)?.provider] || 'Removed account',
    Account: s.owner,
    Model: s.model,
    Day: 'Nov Dec'.split(' ')[s.days > 14 ? 0 : 1] + ' ' + (s.days > 14 ? 45 - s.days : 15 - s.days),
    Month: s.days > 14 ? 'November' : 'December',
    Mode: s.mode,
  }[usageGroup];
}
const total = (rows, k) => rows.reduce((n, s) => n + s[k], 0);
const hitRate = (rows) =>
  rows.length
    ? Math.round(rows.reduce((n, s) => n + s.cache * s.tokens, 0) / total(rows, 'tokens')) + '%'
    : 'Unknown';
function usage() {
  const rows = usageRows(),
    groups = Map.groupBy
      ? Map.groupBy(rows, groupOf)
      : rows.reduce((m, s) => m.set(groupOf(s), [...(m.get(groupOf(s)) || []), s]), new Map());
  const controls = () =>
    sheet(
      'Period and grouping',
      [],
      [
        [
          'Period     ' + usagePeriod,
          () =>
            choose('Period', usagePeriod, ['Today', '7 days', '30 days', 'All'], (t) => {
              usagePeriod = t;
              v.sel = 0;
            }),
        ],
        [
          'Group by   ' + usageGroup,
          () =>
            choose('Group by', usageGroup, groupNames, (t) => {
              usageGroup = t;
              v.sel = 0;
            }),
        ],
      ],
    );
  const days = { Today: 1, '7 days': 7, '30 days': 30, All: null }[usagePeriod];
  const prev = sessions.filter(
    (s) => days && s.days >= days && s.days < 2 * days && (!v.id || s.owner === v.id),
  );
  const diff = (curr, last, fmt) => (!days ? '' : (curr >= last ? '+' : '−') + fmt(Math.abs(curr - last)));
  const metrics = [
    [
      'Tokens',
      compactNumber(total(rows, 'tokens')),
      diff(total(rows, 'tokens'), total(prev, 'tokens'), compactNumber),
    ],
    [
      'Cache hit',
      hitRate(rows),
      prev.length ? diff(parseInt(hitRate(rows)) || 0, parseInt(hitRate(prev)), (n) => n + ' pp') : '',
    ],
    [
      'Est. spend',
      '$' + total(rows, 'cost').toFixed(2),
      diff(total(rows, 'cost'), total(prev, 'cost'), (n) => '$' + n.toFixed(2)),
    ],
    ['Sessions', String(rows.length), diff(rows.length, prev.length, String)],
  ];
  metrics.forEach(([label, value, delta], i) => {
    const x = P + Math.floor((inner * i) / 4);
    put(x, 1, label, 'muted');
    put(x, 3, value, 'strong');
    if (prev.length) put(x + value.length + 2, 3, delta, 'muted');
  });
  const duration = days || Math.max(1, ...rows.map((s) => s.days + 1));
  const totals = Array.from({ length: duration }, (_, i) =>
    total(
      rows.filter((s) => s.days === duration - 1 - i),
      'tokens',
    ),
  );
  heading(P, 6, 'Daily tokens', inner);
  const peak = Math.max(0, ...totals);
  const cw = Math.max(2, Math.floor((inner + 1) / totals.length));
  totals.forEach((n, d) => {
    const h = peak ? Math.round((n * 32) / peak) : 0;
    for (let r = 0; r < 4; r++) {
      const lvl = Math.max(0, Math.min(8, h - (3 - r) * 8));
      const ch = lvl ? '▁▂▃▄▅▆▇█'[lvl - 1] : r === 3 ? '▁' : ' ';
      put(P + d * cw, 8 + r, ch.repeat(cw - 1), lvl ? 'leaf' : 'muted');
    }
  });
  const y = 14,
    w = isCompact() ? inner : Math.floor(inner * 0.59),
    cols = [2, Math.floor(w * 0.38), Math.floor(w * 0.61), Math.floor(w * 0.8)];
  [usageGroup, 'Tokens', 'Est. USD', 'Cache'].forEach((s, i) => put(P + cols[i], y, s, 'muted'));
  let i = 0;
  for (const [label, items] of groups) {
    const r = y + 2 + i++ * 2;
    action(P, r, w, label, () => navigate('Usage detail', { group: label, rows: items }), {
      verb: 'Details',
    });
    put(P + cols[1], r, compactNumber(total(items, 'tokens')).padStart(6));
    put(P + cols[2], r, total(items, 'cost').toFixed(2).padStart(6));
    put(P + cols[3], r, hitRate(items).padStart(5));
  }
  if (!groups.size) put(P, y + 2, 'No recorded sessions for this scope.', 'muted');
  shortcut('f', 'Period/group', controls);
  shortcut(
    'r',
    'Refresh',
    () => {
      receipt = 'Usage refreshed just now.';
    },
    false,
  );
  if (!isCompact() && groups.size) {
    const entry = [...groups][Math.min(v.sel, groups.size - 1)];
    const x = P + w + 5;
    heading(x, y, entry[0], W - P - x);
    put(x, y + 3, 'Turns          ' + total(entry[1], 'turns'));
    put(x, y + 5, 'Compactions    ' + total(entry[1], 'compacts'));
    put(x, y + 7, 'Latest context ' + entry[1][0].context + '%');
  }
  return { context: usagePeriod + ', by ' + usageGroup.toLowerCase() + ', ' + (v.id || 'All accounts') };
}
function usageDetail() {
  const rows = v.rows || usageRows(),
    e = rows[0];
  action(P, 0, 32, 'Back to usage', back, { verb: 'Back to usage' });
  heading(P, 2, v.group || 'Usage detail', inner);
  const vals = [
    ['Tokens', compactNumber(total(rows, 'tokens'))],
    ['Cache hit', hitRate(rows)],
    ['Estimated API spend', '$' + total(rows, 'cost').toFixed(2)],
    ['Latest context', e ? e.context + '%' : 'Unknown'],
    ['Turns', total(rows, 'turns')],
    ['Compactions', total(rows, 'compacts')],
    ['Average TTFT', 'Unknown'],
  ];
  vals.forEach(([k, val], i) => {
    put(P, 4 + i * 2, k, 'muted');
    put(P + 24, 4 + i * 2, val, 'strong');
  });
  const x = isCompact() ? P : P + Math.floor(inner * 0.52),
    y = isCompact() ? 20 : 1;
  heading(x, y, 'Sessions', W - P - x);
  rows.forEach((s, i) => {
    put(x, y + 3 + i * 3, s.title);
    put(x, y + 4 + i * 3, s.owner + '  ' + s.date, 'muted');
  });

  return { title: 'Usage / ' + (v.group || 'Detail'), context: usagePeriod };
}
function startAdd() {
  const provider = 'claude',
    id = suggestId(provider);
  navigate('Add account', {
    form: { provider, id, label: '', priority: '50', login: true, binary: '', isolate: false, share: '' },
  });
}
function suggestId(p) {
  let i = 1;
  while (acct(p + '-' + i)) i++;
  return p + '-' + i;
}
function startEdit(a) {
  navigate('Edit account', { id: a.id, form: { ...a, priority: String(a.priority) } });
}
function addEdit() {
  const adding = v.page === 'Add account',
    f = v.form,
    w = isCompact() ? inner : Math.floor(inner * 0.58);
  const save = () => {
    if (!/^[a-zA-Z0-9_-]{1,64}$/.test(f.id) || (acct(f.id) && (adding || f.id !== v.id))) {
      receipt = 'Choose a unique account ID using letters, digits, - or _.';
      return;
    }
    if (!/^\d+$/.test(f.priority) || Number(f.priority) > 255) {
      receipt = 'Priority must be an integer from 0 to 255.';
      return;
    }
    if (!adding && acct(v.id)?.live && v.id !== f.id) {
      receipt = 'Close the live session before renaming this account.';
      return;
    }
    const old = v.id,
      a = adding
        ? record(f.id, f.provider, f.login ? 'Never checked' : 'Login required', 'Never')
        : acct(old);
    if (!a) return;
    Object.assign(a, { id: f.id, label: f.label, priority: Number(f.priority) });
    if (adding) {
      Object.assign(a, { binary: f.binary, isolate: f.isolate, share: f.share });
      accounts.push(a);
    } else {
      sessions.filter((s) => s.owner === old).forEach((s) => (s.owner = a.id));
      for (const ids of Object.values(chains))
        ids.forEach((id, i) => {
          if (id === old) ids[i] = a.id;
        });
      for (const prior of history) if (prior.id === old) prior.id = a.id;
    }
    back();
    detail(a);
    receipt = adding
      ? (f.login ? 'Profile created. Login completed for ' : 'Profile created for ') + a.id + '.'
      : 'Saved ' + a.id + '.';
  };
  let y = 1;
  action(P, y, w, adding ? 'Create ' + f.id + (f.login ? ' and log in' : '') : 'Save changes', save, {
    primary: true,
    verb: adding ? 'Create' : 'Save',
  });
  y += 3;
  function textField(label, k) {
    field(P, y, w, label, f[k] || 'None', () => edit(label, f[k], (s) => (f[k] = s)));
    y += 2;
  }
  if (adding) {
    field(P, y, w, 'Agent', providers[f.provider], () =>
      choose('Agent', f.provider, Object.keys(providers), (p) => {
        f.provider = p;
        f.id = suggestId(p);
      }),
    );
    y += 2;
  }
  textField('Account ID', 'id');
  textField('Label', 'label');
  textField('Priority', 'priority');
  if (adding) {
    field(
      P,
      y,
      w,
      'Log in after creation',
      f.login ? '[x]' : '[ ]',
      () => {
        f.login = !f.login;
      },
      { check: true },
    );
    y += 2;
    action(P, y, w, (v.advanced ? '▾' : '▸') + ' Advanced profile options', () => {
      v.advanced = !v.advanced;
    });
    y += 2;
    if (v.advanced) {
      textField('Binary', 'binary');
      field(
        P,
        y,
        w,
        'Isolate tools',
        f.isolate ? '[x]' : '[ ]',
        () => {
          f.isolate = !f.isolate;
        },
        { check: true },
      );
      y += 2;
      textField('Extra shared paths', 'share');
    }
  }
  action(P, y + 1, w, 'Cancel', back);
  shortcut('Ctrl-G', adding ? 'Create' : 'Save', save);
  if (!isCompact()) {
    const x = P + w + 4;
    heading(x, 1, 'Profile', W - P - x);
    put(x, 4, providers[f.provider], 'strong');
    wrapText('~/.local/share/toly/profiles/' + f.id, W - P - x).forEach((s, i) =>
      put(x, 6 + i, s, 'muted'),
    );
  }
  return { title: 'Accounts / ' + (adding ? 'Add' : 'Edit'), context: 'Local profile' };
}
function removeDialog(a) {
  if (a.live) return message('Account in use', ['End the live session on ' + a.id + ' before removal.']);
  const remove = () => {
    accounts = accounts.filter((b) => b !== a);
    for (const k of Object.keys(chains)) chains[k] = chains[k].filter((id) => id !== a.id);
    jump('Accounts');
    receipt = 'Removed ' + a.id + '.';
  };
  sheet(
    'Remove ' + a.id + '?',
    ['Profile    ~/.local/share/toly/profiles/' + a.id],
    [
      ['Cancel', () => {}],
      ['Unregister, keep profile files', remove],
      [
        'Purge profile files…',
        () =>
          edit(
            'Purge profile',
            '',
            (s) => {
              if (s === a.id) remove();
              else message('Profile kept', ['The typed ID did not match ' + a.id + '.']);
            },
            'Type the exact account ID: ' + a.id,
          ),
      ],
    ],
  );
}
function importPage(first) {
  navigate(first ? 'Welcome' : 'Import', { marked: { codex: true, claude: false } });
}
function importer() {
  const first = v.page === 'Welcome',
    selected = (v.marked ||= { codex: true, claude: false });
  const add = () => {
    const names = Object.keys(selected).filter((k) => selected[k]);
    if (!names.length) {
      receipt = 'Select a login to import.';
      return;
    }
    const finish = () => {
      for (const p of names) {
        const id = p + '-host';
        const a = acct(id);
        if (a) {
          a.state = 'Never checked';
          a.windows = [];
          a.age = 'Never';
        } else accounts.push(record(id, p, 'Never checked', 'Never'));
      }
      home();
      receipt = 'Imported ' + names.map((p) => p + '-host').join(', ') + '.';
    };
    const replace = names.filter((p) => acct(p + '-host'));
    if (replace.length)
      confirm(
        'Replace saved login?',
        ['Existing profiles: ' + replace.map((p) => p + '-host').join(', ')],
        'Replace saved login',
        finish,
      );
    else finish();
  };
  const w = isCompact() ? inner : Math.floor(inner * 0.6);
  put(P, 1, first ? 'Set up Toly' : 'Import existing logins', 'strong');
  put(P, 3, 'Select the local logins to bring into Toly.', 'muted');
  action(P, 6, w, 'Import selected (' + Object.values(selected).filter(Boolean).length + ')', add, {
    primary: true,
    verb: 'Import',
  });
  for (const [i, p] of ['codex', 'claude'].entries()) {
    action(
      P,
      9 + i * 2,
      w,
      (selected[p] ? '[x] ' : '[ ] ') + providers[p] + '   ' + p + '-host',
      () => {
        selected[p] = !selected[p];
      },
      { verb: 'Toggle', check: true },
    );
  }
  put(P, 14, 'Antigravity: no local login found', 'muted');
  action(P, 17, w, 'Add account manually', startAdd);
  action(P, 18, w, first ? 'Skip setup' : 'Cancel', first ? home : back);
  shortcut('Ctrl-G', 'Import', add);
  return { context: 'Local login discovery' };
}
const findings = [
  [
    'Warning',
    'MCP settings differ',
    'codex-host',
    'The profile has a different filesystem server definition.',
    'Review the shared definition in Settings / Tools.',
  ],
  ['Passed', 'Provider binaries', 'Local PATH', 'All configured agent binaries were found.', ''],
  ['Passed', 'Shared links', 'Profiles', 'Shared settings and skill links resolve.', ''],
  ['Passed', 'Credential permissions', 'Profiles', 'Credential files have owner-only permissions.', ''],
  ['Passed', 'Profile registry', 'Accounts', 'Every registered profile has a directory.', ''],
  ['Passed', 'Config, state and telemetry', 'Local storage', 'All three stores were readable.', ''],
  ['Passed', 'Legacy sharing', 'Profiles', 'No legacy sharing rules found.', ''],
];
function doctor() {
  const list = findings.filter((f) => f[0] !== 'Warning' || acct('codex-host'));
  const w = isCompact() ? inner : Math.floor(inner * 0.55);
  const problems = list.filter((f) => f[0] !== 'Passed'),
    passed = list.filter((f) => f[0] === 'Passed'),
    shownList = [...problems];
  let y = 1;
  const row = ([level, label, scope, desc, advice]) => {
    action(P, y, w, label, () => message(label, [scope, desc, advice].filter(Boolean)), {
      verb: 'Read finding',
    });
    put(P + w - 11, y, level, level === 'Passed' ? 'muted' : level === 'Warning' ? 'warn' : 'danger');
    y += 2;
  };
  problems.forEach(row);
  if (!problems.length) {
    put(P, y, 'No problems found.', 'leaf');
    y += 2;
  }
  action(P, y, w, (v.expand ? '▾ ' : '▸ ') + '✓ ' + passed.length + ' checks passed', () => {
    v.expand = !v.expand;
  }, { verb: v.expand ? 'Collapse' : 'Expand', style: 'leaf' });
  y += 2;
  if (v.expand) {
    passed.forEach(row);
    shownList.push(null, ...passed);
  } else shownList.push(null);
  if (!isCompact()) {
    const f = shownList[Math.min(v.sel, shownList.length - 1)] || shownList[0] || passed[0],
      x = P + w + 6;
    heading(x, 1, f[1], W - P - x);
    put(x, 4, f[2], 'muted');
    [...wrapText(f[3], W - P - x), '', ...wrapText(f[4], W - P - x)].forEach((s, i) => put(x, 7 + i, s));
  }
  const reload = () => {
    receipt = 'Installation checks completed just now.';
  };
  shortcut('r', 'Recheck', reload);
  return { context: 'Local checks, cached' };
}
