// Score the annotated portions of source text. Ranges are UTF-8 byte offsets.
export const ROLES = [
  'keyword', 'function', 'function.method', 'type', 'type.builtin', 'variable',
  'variable.parameter', 'property', 'constant', 'string', 'string.escape',
  'string.regex', 'comment', 'comment.documentation', 'number', 'operator',
  'punctuation', 'tag', 'attribute', 'constant.builtin', 'variable.builtin',
  'function.builtin', 'function.macro', 'constructor', 'module',
];

export const BASIC = new Set([
  'keyword', 'string', 'string.escape', 'string.regex', 'comment',
  'comment.documentation', 'number', 'operator', 'punctuation',
]);

export function compileCase(language, item, grammar) {
  if (!/^[a-z0-9][a-z0-9_.-]*$/.test(item.id) ||
      !['normal', 'edge', 'embedded', 'recovery'].includes(item.kind) || !Array.isArray(item.segments)) {
    throw new Error(`${language}: invalid case ${item.id}`);
  }
  const annotations = [];
  let source = '';
  let offset = 0;
  for (const segment of item.segments) {
    const labelled = Array.isArray(segment);
    const text = labelled ? segment[1] : segment;
    const role = labelled ? segment[0] : undefined;
    if (typeof text !== 'string' || (labelled &&
        (segment.length !== 2 || (role !== null && !ROLES.includes(role)) || !/[^\r\n]/u.test(text)))) {
      throw new Error(`${language}/${item.id}: invalid segment ${JSON.stringify(segment)}`);
    }
    const end = offset + Buffer.byteLength(text);
    if (labelled) annotations.push({start: offset, end, role, text});
    source += text;
    offset = end;
  }
  if (!source || !annotations.length) throw new Error(`${language}/${item.id}: empty sample or annotations`);
  return {language, id: item.id, kind: item.kind, source, annotations, ...(grammar ? {grammar} : {})};
}

function counter() {
  return Object.fromEntries(ROLES.map(role => [role, {tp: 0, fp: 0, fn: 0}]));
}

export function emptyScore() {
  return {
    units: 0, exact: 0, positive: 0, negative: 0, negativeWrong: 0,
    wrongRole: 0, missing: 0, partial: 0, extra: 0,
    chars: 0, charsCorrect: 0, roles: counter(), charRoles: counter(),
    confusion: Object.create(null),
  };
}

function addRole(counts, role, key) {
  if (role !== null) counts[role][key]++;
}

function addPair(confusion, expected, observed) {
  const row = confusion[expected ?? 'plain'] ??= Object.create(null);
  const key = observed ?? 'plain';
  row[key] = (row[key] ?? 0) + 1;
}

export function mergeScores(scores) {
  const total = emptyScore();
  for (const score of scores) {
    for (const key of ['units', 'exact', 'positive', 'negative', 'negativeWrong', 'wrongRole',
      'missing', 'partial', 'extra', 'chars', 'charsCorrect']) total[key] += score[key];
    for (const role of ROLES) {
      for (const name of ['tp', 'fp', 'fn']) {
        total.roles[role][name] += score.roles[role][name];
        total.charRoles[role][name] += score.charRoles[role][name];
      }
    }
    for (const [expected, row] of Object.entries(score.confusion)) {
      const target = total.confusion[expected] ??= Object.create(null);
      for (const [observed, count] of Object.entries(row)) target[observed] = (target[observed] ?? 0) + count;
    }
  }
  return total;
}

function ratio(numerator, denominator) {
  return denominator ? numerator / denominator : null;
}

export function rates({tp, fp, fn}) {
  return {tp, fp, fn, precision: ratio(tp, tp + fp), recall: ratio(tp, tp + fn), f1: ratio(2 * tp, 2 * tp + fp + fn)};
}

function summarizeRoles(roles, names = ROLES) {
  const results = Object.fromEntries(names.map(name => [name, rates(roles[name])]));
  const present = Object.values(results).filter(role => role.f1 !== null);
  const totals = present.reduce((sum, role) => ({tp: sum.tp + role.tp, fp: sum.fp + role.fp, fn: sum.fn + role.fn}), {tp: 0, fp: 0, fn: 0});
  return {...rates(totals), macroF1: present.length ? present.reduce((sum, role) => sum + role.f1, 0) / present.length : null, roles: results};
}

export function summarize(score) {
  return {
    ...score,
    exactAccuracy: ratio(score.exact, score.units),
    characterAccuracy: ratio(score.charsCorrect, score.chars),
    negativeErrorRate: ratio(score.negativeWrong, score.negative),
    classification: summarizeRoles(score.roles),
    basic: summarizeRoles(score.roles, ROLES.filter(role => BASIC.has(role))),
    complex: summarizeRoles(score.roles, ROLES.filter(role => !BASIC.has(role))),
    characterClassification: summarizeRoles(score.charRoles),
  };
}

function codepoints(source) {
  const points = [];
  let offset = 0;
  let line = 1;
  let column = 1;
  for (const char of source) {
    const end = offset + Buffer.byteLength(char);
    points.push({start: offset, end, char, line, column});
    offset = end;
    if (char === '\n') { line++; column = 1; }
    else column++;
  }
  return points;
}

// The fallback returns one tiled range per physical line, omitting line breaks.
// Plugin probes tile the document. Both are projected onto the same scalar values.
export function inspectSpans(source, spans) {
  const points = codepoints(source);
  const size = Buffer.byteLength(source);
  const boundaries = new Set([0, size, ...points.map(point => point.start)]);
  const structuralErrors = [];
  const valid = [];
  let previous = 0;
  for (const span of spans) {
    if (!Array.isArray(span) || span.length !== 3) {
      structuralErrors.push({span, reason: 'invalid tuple'});
      continue;
    }
    const [start, end, role] = span;
    if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start < previous ||
        start >= end || end > size || !boundaries.has(start) || !boundaries.has(end) ||
        (role !== null && !ROLES.includes(role))) {
      structuralErrors.push({span, reason: 'invalid range, ordering, UTF-8 boundary, or role'});
      continue;
    }
    valid.push(span);
    previous = end;
  }
  let index = 0;
  let uncovered = 0;
  let colored = 0;
  let visible = 0;
  for (const point of points) {
    while (index < valid.length && valid[index][1] <= point.start) index++;
    const span = valid[index];
    const covered = span && span[0] <= point.start && point.end <= span[1];
    point.role = covered ? span[2] : null;
    if (point.char === '\r' || point.char === '\n') continue;
    if (!covered) uncovered++;
    if (point.role !== null) colored++;
    visible++;
  }
  if (uncovered) structuralErrors.push({reason: 'uncovered non-linebreak characters', count: uncovered});
  return {points, structuralErrors, visible, colored, coloredRatio: ratio(colored, visible)};
}

export function scoreCase(item, spans) {
  const inspection = inspectSpans(item.source, spans);
  const score = emptyScore();
  const errors = [];
  let cursor = 0;
  for (const annotation of item.annotations) {
    while (cursor < inspection.points.length && inspection.points[cursor].end <= annotation.start) cursor++;
    const first = inspection.points[cursor];
    const observed = new Set();
    let matching = 0;
    let count = 0;
    const expected = annotation.role;
    while (cursor < inspection.points.length && inspection.points[cursor].start < annotation.end) {
      const point = inspection.points[cursor++];
      if (point.char === '\r' || point.char === '\n') continue;
      const actual = point.role;
      observed.add(actual);
      count++;
      addPair(score.confusion, expected, actual);
      if (actual === expected) {
        matching++;
        addRole(score.charRoles, expected, 'tp');
      } else {
        addRole(score.charRoles, expected, 'fn');
        addRole(score.charRoles, actual, 'fp');
      }
    }
    if (!count) throw new Error(`${item.language}/${item.id}: annotation with no measured characters`);
    score.units++;
    score.chars += count;
    score.charsCorrect += matching;
    if (expected === null) score.negative++;
    else score.positive++;

    if (matching === count) {
      score.exact++;
      addRole(score.roles, expected, 'tp');
      continue;
    }
    addRole(score.roles, expected, 'fn');
    for (const actual of observed) if (actual !== expected) addRole(score.roles, actual, 'fp');
    let category;
    if (expected === null) { score.negativeWrong++; category = 'extra'; }
    else if (observed.size === 1 && observed.has(null)) category = 'missing';
    else if (observed.size === 1) category = 'wrongRole';
    else category = 'partial';
    score[category]++;
    errors.push({language: item.language, case: item.id, kind: item.kind, line: first.line,
      column: first.column, start: annotation.start, end: annotation.end, text: annotation.text,
      expected, observed: [...observed], category, correctCharacters: matching, totalCharacters: count});
  }
  return {score, errors, structuralErrors: inspection.structuralErrors,
    coverage: {visible: inspection.visible, colored: inspection.colored, coloredRatio: inspection.coloredRatio}};
}

export function distribution(values) {
  if (!values.length || values.some(value => !Number.isFinite(value) || value < 0)) throw new Error('invalid timing samples');
  const sorted = [...values].sort((a, b) => a - b);
  const point = q => sorted[Math.max(0, Math.ceil(q * sorted.length) - 1)];
  return {samples: sorted.length, min: sorted[0], p50: point(0.5), p95: point(0.95), p99: point(0.99), max: sorted.at(-1)};
}

function luminance(hex) {
  if (!/^#[0-9a-f]{6}$/i.test(hex)) throw new Error(`invalid colour: ${hex}`);
  const rgb = [1, 3, 5].map(start => parseInt(hex.slice(start, start + 2), 16) / 255);
  const [r, g, b] = rgb.map(n => n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4);
  return r * 0.2126 + g * 0.7152 + b * 0.0722;
}

export function measureTheme(theme) {
  const background = luminance(theme.background);
  const roles = Object.fromEntries([['plain', theme.plain], ...Object.entries(theme.roles)].map(([name, color]) => {
    const value = luminance(color);
    return [name, {color, contrast: (Math.max(value, background) + 0.05) / (Math.min(value, background) + 0.05)}];
  }));
  return {background: theme.background, roles, below4_5: Object.keys(roles).filter(name => roles[name].contrast < 4.5)};
}
