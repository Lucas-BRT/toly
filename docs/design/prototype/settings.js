'use strict';
const onOff = ['On', 'Off'],
  offOn = ['Off', 'On'],
  formats = ['Blocks', 'Percent', 'ASCII', 'Compact'],
  modes = ['Native', 'Observe', 'Adaptive'];
const descriptions = {
  Interface: 'Appearance and input in the dashboard.',
  'Status line': 'Quota and telemetry inside each agent.',
  'Quota checks': 'Refresh cached quota while the dashboard is open.',
  Autocompact: 'Context limits, cost curves and calibration.',
  Routing: 'Choose a project policy, account preference or fallback chain.',
  Profiles: 'Shared configuration across isolated profiles.',
  Tools: 'MCP servers and skills shared with agent profiles.',
  Privacy: 'Control anonymous sharing of numeric quota samples.',
  Updates: 'Release channel and installed provider CLIs.',
  Background: 'Probe timer, completion and shell wrappers.',
  Advanced: 'Per-model overrides and status line metrics.',
  Doctor: 'Inspect local installation checks and advice.',
};
const metrics = ['Cache hit', 'Context', 'Tokens', 'Cost', 'TTFT', 'Turns', 'Compact warning'];
const modelFields = [
  'Context window',
  'Long-context cliff',
  'Long-ctx input multiplier',
  'Long-ctx output multiplier',
  'Model cache TTL',
  'Min cache tokens',
  'Cache read multiplier',
  'Cache write multiplier',
  'Output multiplier',
  'Input USD per MTok',
  'Output USD per MTok',
  'Model warm savings',
  'Model cold savings',
  'Model horizon',
];
const settingsSpec = {
  Interface: [
    ['Theme', ['Mata dark', 'Mata light']],
    ['Motion', ['Full', 'Reduced', 'Off']],
    ['Mascot', ['Armadillo', 'Text only']],
    ['Mouse wheel', onOff],
  ],
  'Status line': [
    ['Show status line', onOff],
    ['Direction', ['Left', 'Used']],
    ['Format', formats],
    ['Reset countdown', onOff],
    ['Colour', ['Auto', 'Always', 'Never']],
    ['Telemetry summary', onOff],
    ['Detail', ['Standard', 'Compact', 'Full']],
    ['Summary format', ['Inherit', ...formats]],
    ...Object.keys(providers).map((p) => ['Enable ' + providers[p], onOff]),
  ],
  'Quota checks': [
    ['Refresh while open', onOff],
    ...Object.keys(providers).map((p) => [
      providers[p] + ' interval',
      [p === 'claude' ? '10 min' : '5 min', '15 min', '30 min'],
    ]),
  ],
  Autocompact: [
    ['Mode', modes],
    ['Preset', ['Balanced', 'Economic', 'Focus']],
    ['Calibration', ['Auto', 'Periodic', 'Manual']],
    ['Calibration interval', ['7 days', '30 days']],
    ['Model profile', ['Sonnet', 'Gemini Pro', 'Codex']],
  ],
  Profiles: [['Config sync', onOff]],
  Privacy: [['Share quota telemetry', offOn]],
  Updates: [
    ['Check for updates', onOff],
    ['Release channel', ['Stable', 'Preview']],
  ],
  Background: [['Timer interval', ['15 min', '5 min', '30 min', '60 min']]],
  Advanced: [
    ['Diagnostics', offOn],
    ['Savings estimate', offOn],
    ['Break-even point', offOn],
    ...metrics.flatMap((m) => [
      [m + ' visible', onOff],
      [m + ' style', ['Inherit', ...formats]],
    ]),
    ['Hide defer advice', offOn],
    ['Account stats panel', onOff],
    ['Cache TTL', ['5 min', '10 min', '30 min']],
    ['Warm min savings', ['10k', '15k', '25k']],
    ['Cold min savings', ['15k', '25k', '40k']],
    ['Payback horizon', ['5 turns', '10 turns']],
    ['Model mode', ['Inherit', ...modes]],
    ...modelFields.map((k) => [k, null]),
  ],
};
function settingVal(k, choices) {
  return prefs[k] ?? choices?.[0] ?? 'Inherit';
}
function changeSetting(k, choices) {
  const value = settingVal(k, choices);
  if (choices === onOff || choices === offOn) {
    prefs[k] = value === 'On' ? 'Off' : 'On';
    return;
  }
  const save = (t) => {
    prefs[k] = t;
  };
  if (choices) choose(k, value, choices, save);
  else edit(k, value, save);
}
function openCategory(cat) {
  if (cat === 'Doctor' || cat === 'Routing') navigate(cat);
  else navigate('Category', { cat });
}
function settingsIndex() {
  const w = isCompact() ? inner : 20;
  categories.forEach((c, i) => action(P, 1 + i * 2, w, c, () => openCategory(c)));
  shortcut('→', 'Open', () => openCategory(categories[v.sel]), false);
  if (!isCompact()) {
    const c = categories[v.sel] || 'Interface',
      x = P + w + 6,
      cw = W - P - x;
    (settingsSpec[c] || []).forEach(([k, values], i) => {
      put(x, 1 + i * 2, k);
      put(x + Math.min(30, Math.floor(cw * 0.5)), 1 + i * 2, settingVal(k, values), 'muted');
    });
  }
  return { context: 'Global preferences' };
}
let toolsList;
function toolsPage(w) {
  let y = 1;
  for (const kind of ['MCP servers', 'Skills']) {
    heading(P, y, kind, w);
    y += 3;
    const entries = toolsList.filter((t) => t.kind === kind);
    for (const t of entries) {
      field(P, y, w, t.name, t.targets.length + ' agents', () => toolTargets(t), { verb: 'Configure' });
      y += 2;
    }
    action(P, y, w, kind === 'Skills' ? 'Add skill…' : 'Add server…', () =>
      edit(kind === 'Skills' ? 'Skill directory' : 'Server name', '', (name) => {
        if (!name.trim()) return;
        const create = (source) => {
          toolsList.push({ kind, name: name.trim(), source, targets: Object.keys(providers) });
          receipt = 'Added ' + name + '.';
        };
        if (kind === 'Skills') create(name);
        else
          edit('Server command or URL', '', (source) => {
            if (source.trim()) create(source);
          });
      }),
    );
    y += 3;
  }
  action(P, y, w, 'Sync profiles', () =>
    confirm(
      'Sync tools to profiles?',
      ['Apply shared MCP and skill definitions to registered profiles.'],
      'Sync profiles',
      () => {
        receipt = 'Shared definitions synced to ' + accounts.length + ' profiles.';
      },
    ),
  );
}
function toolTargets(t) {
  sheet(
    t.name,
    [t.source],
    Object.keys(providers).map((p) => [
      (t.targets.includes(p) ? '[x] ' : '[ ] ') + providers[p],
      () => {
        t.targets = t.targets.includes(p) ? t.targets.filter((id) => id !== p) : [...t.targets, p];
        toolTargets(t);
      },
    ]),
  );
}
function category() {
  const c = v.cat,
    w = isCompact() ? inner : Math.floor(inner * 0.54);
  const spec = (settingsSpec[c] || []).slice();
  if (c === 'Advanced')
    spec.push(
      ...Object.keys(providers).map((p) => [providers[p] + ' mode', ['Inherit', ...modes]]),
      ...accounts.map((a) => [a.id + ' mode', ['Inherit', ...modes]]),
    );
  if (c === 'Tools') toolsPage(w);
  else {
    let y = 1;
    shortcut('←', 'Back', back, false);
    for (const [k, choices] of spec) {
      field(P, y, w, k, settingVal(k, choices), () => changeSetting(k, choices), {
        check: choices === onOff || choices === offOn,
      });
      y += 2;
    }
    const add = (label, fn) => {
      action(P, y, w, label, fn);
      y += 2;
    };
    if (c === 'Autocompact')
      add('Calibrate…', () => {
        const model = prefs['Model profile'] || 'Sonnet';
        confirm(
          'Apply calibration?',
          [
            model + ', ' + (prefs.Preset || 'Balanced') + ' preset',
            'Current trigger     ' + (prefs.trigger || 'Native'),
            'Proposed trigger    72% context',
            'Based on 12 local sample turns.',
          ],
          'Apply trigger',
          () => {
            prefs.trigger = '72%';
            prefs.Mode = 'Adaptive';
            receipt = 'Applied trigger to ' + model + '.';
          },
        );
      });
    if (c === 'Advanced')
      add('Reset model overrides', () =>
        confirm('Reset model overrides?', [prefs['Model profile'] || 'Sonnet'], 'Reset model', () =>
          modelFields.forEach((k) => delete prefs[k]),
        ),
      );
    if (c === 'Privacy')
      add('What is shared?', () =>
        message('Anonymous quota samples', [
          'Sharing is off by default.',
          'Opt in to share numeric quota samples. Conversations and account IDs stay local.',
        ]),
      );
    if (c === 'Updates')
      for (const label of ['Check now', 'Update Toly', 'Update provider CLIs'])
        add(label, () =>
          confirm(
            label + '?',
            [
              label === 'Update Toly'
                ? 'Release channel: ' + settingVal('Release channel', ['Stable'])
                : 'Installed binaries on this machine',
            ],
            label,
            () => {
              receipt = label === 'Check now' ? 'Release check completed.' : 'Update completed.';
            },
          ),
        );
    if (c === 'Background')
      for (const label of [
        'Install probe timer',
        'Remove probe timer',
        'Install completion',
        'Enable shell wrappers',
      ])
        add(label, () =>
          confirm(label + '?', ['Applies to the current user.'], label, () => {
            receipt = label + ' complete.';
          }),
        );
  }
  if (!isCompact()) {
    const x = P + w + 5,
      cw = W - P - x;
    heading(
      x,
      1,
      c === 'Autocompact' ? 'Calibration curve' : c === 'Status line' ? 'Status line preview' : 'Scope',
      cw,
    );
    const lines =
      c === 'Autocompact'
        ? [
            'Estimated cost per turn',
            '▁▁▁▂▂▃▄▅▆█',
            'Low context           High context',
            'Trigger: ' + (prefs.trigger || 'Native'),
          ]
        : c === 'Status line'
          ? [
              prefs['Show status line'] === 'Off'
                ? 'Bridge disabled'
                : 'claude  ' +
                  (prefs.Direction === 'Used' ? '13% used' : '87% left') +
                  (prefs['Reset countdown'] === 'Off' ? '' : '  11:09'),
              'Profile: claude-work',
            ]
          : [descriptions[c], 'User configuration: config.toml'];
    lines
      .flatMap((s) => [...wrapText(s, cw), ''])
      .forEach((s, i) => put(x, 4 + i, s, i === 2 && c === 'Autocompact' ? 'leaf' : 'muted'));
  }
  return { title: 'Settings / ' + c, context: 'config.toml' };
}
function routing() {
  const width = isCompact() ? inner : Math.floor(inner * 0.55);
  let y = 1;
  function routeField(label, vals, initial, project = true) {
    const val = prefs[label] || initial;
    field(P, y, width, label, val, () =>
      choose(label, val, vals, (t) => {
        const apply = () => {
          prefs[label] = t;
          v.disclosed = true;
          receipt = 'Saved ' + label.toLowerCase() + '.';
        };
        if (project && !v.disclosed)
          confirm(
            'Write .toly.toml?',
            ['Rewriting the project file removes its TOML comments.'],
            'Save project change',
            apply,
          );
        else apply();
      }),
    );
    y += 2;
  }
  heading(P, y, 'Project (.toly.toml)', width);
  y += 3;
  routeField('Project policy', policies, 'most-quota');
  routeField('Default chain', ['None', ...Object.keys(chains), 'all-priority', 'all-quota'], 'None');
  const prefKey = (p) => providers[p] + ' preference';
  for (const p of Object.keys(providers))
    if (prefs[prefKey(p)] && prefs[prefKey(p)] !== 'None')
      routeField(prefKey(p), ['None', ...accounts.filter((a) => a.provider === p).map((a) => a.id)], 'None');
  action(P, y, width, '+ Add preference', () =>
    choose('Agent', '', Object.keys(providers), (p) =>
      choose(prefKey(p), 'None', ['None', ...accounts.filter((a) => a.provider === p).map((a) => a.id)], (id) => {
        prefs[prefKey(p)] = id;
      }),
    ),
    { style: 'muted' },
  );
  y += 2;
  y++;
  heading(P, y, 'Global (config.toml)', width);
  y += 3;
  routeField('Global policy', policies, 'priority', false);
  heading(P, ++y, 'Fallback chains', width);
  y += 2;
  for (const name of [...Object.keys(chains), 'all-priority', 'all-quota']) {
    action(
      P,
      y++,
      width,
      name + (chains[name] ? '' : '  (built-in)'),
      () =>
        chains[name]
          ? chainEditor(name)
          : message(
              name,
              ranked(accounts, name === 'all-quota' ? 'most-quota' : 'priority').map(
                (a) => a.id + '   ' + a.state,
              ),
            ),
      { id: name },
    );
  }
  shortcut('n', 'New chain', () => chainEditor());
  shortcut(
    'x',
    'Delete',
    () => {
      const name = buttons[v.sel]?.id;
      if (chains[name])
        confirm(
          'Delete ' + name + '?',
          ['Remove this user-defined fallback chain.'],
          'Delete chain',
          () => {
            delete chains[name];
          },
        );
    },
    false,
  );
  const x = isCompact() ? P : P + width + 5,
    top = isCompact() ? y + 3 : 1;
  heading(x, top, 'Selection queue', W - P - x);
  ranked(accounts).forEach((a, i) => {
    const r = top + 3 + i * 2,
      [mark, color] = states[a.state],
      left = a.windows?.find((w) => w.left !== null)?.left;
    put(x, r, mark, color);
    put(x + 2, r, a.id);
    if (left != null) {
      drawMeter(x + 18, r, 10, left, left ? 'leaf' : 'warn');
      put(x + 29, r, left + '%');
    } else put(x + 18, r, a.state, color);
  });
  if (isCompact()) action(x, top + 4 + accounts.length * 2, 35, 'Back', back);
  return { title: 'Settings / Routing', context: '~/Projects/toly' };
}
function chainEditor(name) {
  navigate('Chain editor', {
    form: { old: name, name: name || 'new-chain', ids: (chains[name] || []).slice() },
  });
}
function chainPage() {
  const f = v.form,
    w = isCompact() ? inner : Math.floor(inner * 0.6);
  field(P, 1, w, 'Chain name', f.name, () => edit('Chain name', f.name, (t) => (f.name = t)));
  heading(P, 4, 'Fallback order', w);
  const move = (i, delta) => {
    const to = i + delta;
    if (to < 0 || to >= f.ids.length) return;
    [f.ids[i], f.ids[to]] = [f.ids[to], f.ids[i]];
    v.sel = to + 1;
  };
  f.ids.forEach((id, i) =>
    action(
      P,
      7 + i * 2,
      w,
      String(i + 1).padStart(2) + '    ' + id,
      () =>
        sheet(
          id,
          [],
          [
            ['Move up', () => move(i, -1)],
            ['Move down', () => move(i, 1)],
            [
              'Remove member',
              () => {
                f.ids.splice(i, 1);
              },
            ],
          ],
        ),
      { verb: 'Member actions', id },
    ),
  );
  let y = 8 + f.ids.length * 2;
  action(P, y, w, 'Add member', () =>
    choose(
      'Add member',
      '',
      accounts.map((a) => a.id).filter((id) => !f.ids.includes(id)),
      (id) => f.ids.push(id),
    ),
  );
  const save = () => {
    if (
      !f.name.trim() ||
      !f.ids.length ||
      ['all-quota', 'all-priority'].includes(f.name) ||
      (f.name !== f.old && chains[f.name])
    ) {
      receipt = 'Use a unique chain name and at least one member.';
      return;
    }
    if (f.old) delete chains[f.old];
    chains[f.name] = f.ids.slice();
    back();
    receipt = 'Saved ' + f.name + '.';
  };
  action(P, y + 3, w, 'Save chain', save, { verb: 'Save' });
  action(P, y + 4, w, 'Cancel', back);
  shortcut('Ctrl-G', 'Save', save);
  shortcut(
    'K',
    'Move up',
    () => {
      const i = f.ids.indexOf(buttons[v.sel]?.id);
      if (i >= 0) move(i, -1);
    },
    false,
  );
  shortcut(
    'J',
    'Move down',
    () => {
      const i = f.ids.indexOf(buttons[v.sel]?.id);
      if (i >= 0) move(i, 1);
    },
    false,
  );
  return { title: 'Routing / Chain editor', context: 'Draft, config.toml' };
}
