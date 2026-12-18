'use strict';
// Each sample keeps its source window, unit, local reset and freshness.
const providers = {
  agy: 'Antigravity',
  claude: 'Claude Code',
  codex: 'Codex',
  copilot: 'Copilot',
  opencode: 'OpenCode',
};
const sample = (label, left, reset, extra = {}) => ({ label, left, reset, ...extra });
const record = (id, provider, state, age, windows = [], extra = {}) => ({
  id,
  provider,
  state,
  age,
  windows,
  priority: 50,
  label: '',
  ...extra,
});
const seedAccounts = [
  record('viviane', 'agy', 'Partial', '5m', [
    sample('Gemini 5h', 100, '12:03'),
    sample('Gemini week', 100, 'Tue 00:12'),
    sample('Claude+GPT week', 0, 'Fri 18:04'),
  ]),
  record('claude-work', 'claude', 'Ready', '1m', [
    sample('5h', 87, '11:09'),
    sample('Week', 40, 'Sun 04:59'),
  ]),
  record(
    'codex-lab',
    'codex',
    'Cooldown',
    '8m',
    [sample('5h', 0, '10:45'), sample('Week', 69, 'Sat 06:41')],
    { until: '10:45' },
  ),
  record('agy-studio', 'agy', 'Exhausted', '4m', [
    sample('Gemini week', 0, 'Wed 15:08'),
    sample('Claude+GPT week', 0, 'Fri 16:00'),
  ]),
  record('copilot-dev', 'copilot', 'Login required', '2d', [
    sample('Premium requests', null, 'Jan 1', { count: '84 / 300 used', old: true }),
  ]),
  record('codex-host', 'codex', 'Probe error', '2d', [
    sample('5h', null, 'Unknown'),
    sample('Week', 69, 'Sat 06:41', { old: true }),
  ]),
  record('opencode-home', 'opencode', 'Disabled', '1d', [
    sample('Free requests', null, 'Unknown', { count: '18 / 50 used', old: true }),
  ]),
  record('claude-lab', 'claude', 'Never checked', 'Never'),
];
const states = {
  Ready: ['●', 'leaf'],
  Partial: ['◐', 'leaf'],
  Cooldown: ['◷', 'warn'],
  Exhausted: ['○', 'warn'],
  'Login required': ['!', 'warn'],
  'Probe error': ['×', 'danger'],
  Disabled: ['–', 'muted'],
  'Never checked': ['○', 'muted'],
};
const sessionsSeed = [
  ['Review the routing queue', 'viviane', 'toly', '07:02', 18, 42000, 78, 55, 1],
  ['Fix the probe timer', 'claude-work', 'toly', 'Yesterday', 12, 27000, 88, 32, 0],
  ['Quota window parsing', 'viviane', 'toly', 'Dec 12', 24, 61000, 82, 64, 2],
  ['Profile isolation', 'claude-work', 'dotfiles', 'Dec 11', 9, 19500, 92, 24, 0],
  ['Trim stale snapshots', 'viviane', 'toly', 'Dec 10', 8, 13000, 70, 21, 0],
  ['Update shell completion', 'claude-work', 'dotfiles', 'Nov 26', 14, 28000, 85, 38, 1],
].map(([title, owner, folder, date, turns, tokens, cache, context, compacts], i) => ({
  title,
  owner,
  folder,
  date,
  turns,
  tokens,
  cache,
  context,
  compacts,
  days: [0, 1, 3, 4, 5, 19][i],
  mode: i % 2 ? 'observe' : 'native',
  model: i % 2 ? 'Sonnet' : 'Gemini Pro',
  cost: tokens / 100000,
}));
const compactNumber = (n) =>
  Intl.NumberFormat('en', { notation: 'compact', maximumFractionDigits: 1 }).format(n);
const clone = (data) => JSON.parse(JSON.stringify(data));
const eligible = (a) => a && ['Ready', 'Partial', 'Never checked'].includes(a.state);
const policies = ['most-quota', 'priority', 'soonest-reset'];
const categories = [
  'Interface',
  'Status line',
  'Quota checks',
  'Autocompact',
  'Routing',
  'Profiles',
  'Tools',
  'Privacy',
  'Updates',
  'Background',
  'Advanced',
  'Doctor',
];
// MAIN_OPEN and MAIN_PEEK, copied from crates/toly-mascot/src/art.rs.
const openArt = [
  '..............HHHHHHHHHHHH........',
  '..........HHHHAAGAAGAAGAHHHH......',
  '......EE..HHAGAAGAAGAAGAAAAAAA....',
  '......EEHHHHAGAAGAAGAAGAAAAAAAAA..',
  '....HHHHFFHHAGAAGAAGAAGAAAAAAAAA..',
  '..HHOOFFFFKKAAAAAAAAAAAAAAAAAAAAKK',
  'PPFFFF....KKKK..........KKKK....KK',
  '........CCCC............KKKKKK....',
];
const peekArt = [
  '..................................',
  '............HHHHHHHHHH............',
  '........EEHHAAGAAGAAGAAAHH........',
  '......HHEEAAAAGAAGAAGAAAAAAA......',
  '....HHHHAAAAAAGAAGAAGAAAAAAA......',
  '..HHOOFFAAAAAAGAAGAAGAAAAAAA......',
  'PPFFFFFFAAAAAAGAAGAAGAAAAA........',
  '....CCCC....AAAAAAAAAA............',
];
const pigment = {
  A: '#a8825c',
  H: '#d9b98e',
  G: '#4a3222',
  K: '#6e5446',
  F: '#96775f',
  C: '#ead9bd',
  O: '#140c08',
  P: '#c08a7c',
  E: '#8a6650',
};
function tidy(art) {
  const rows = art.map((r) => [...r]);
  for (let y = 0; y < 8; y += 2)
    for (let x = 0; x < 34; x += 2) {
      const cell = [rows[y][x], rows[y][x + 1], rows[y + 1][x], rows[y + 1][x + 1]];
      if (['H', 'A', 'G'].every((p) => cell.includes(p)))
        for (let j = y; j < y + 2; j++)
          for (let i = x; i < x + 2; i++) if (rows[j][i] === 'H') rows[j][i] = 'A';
    }
  return rows;
}
// pose.rs resting ball: majority pigment of the same 4×4 samples, first-seen ties.
function restingBall() {
  return Array.from({ length: 8 }, (_, y) =>
    Array.from({ length: 34 }, (_, x) => {
      const votes = new Map();
      for (let i = 0; i < 4; i++)
        for (let j = 0; j < 4; j++) {
          const u = ((x + (i + 0.5) / 4 - 17) * 4.2) / 40,
            v = (y + (j + 0.5) / 4 - 4) / 4;
          let p = 'A';
          if (u * u + v * v > 1) p = '.';
          else if ((u + 0.55) ** 2 + (v + 0.15) ** 2 < 0.13) p = 'H';
          else if ((u + 0.45) ** 2 + (v - 0.45) ** 2 < 0.05) p = 'E';
          else if (Math.abs(v) < 0.72 && [0.02, 0.42].some((g) => Math.abs(u - g) < 0.09)) p = 'G';
          votes.set(p, (votes.get(p) || 0) + 1);
        }
      return [...votes].sort((a, b) => b[1] - a[1])[0][0];
    }),
  );
}
const art = { Ready: tidy(openArt), Peek: tidy(peekArt), Ball: restingBall() };
function stride(frame) {
  const shift = [0, 2, 0, -2, 0, 2][frame % 6];
  return art.Ready.map((row, y) => row.map((p, x) => (y < 6 || x < 6 ? p : row[x - shift] || '.')));
}
