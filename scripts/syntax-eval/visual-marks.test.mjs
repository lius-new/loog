import test from 'node:test';
import assert from 'node:assert/strict';
import {buildMarks} from './visual-marks.mjs';

function rendered(source) {
  const segmenter = new Intl.Segmenter(undefined, {granularity: 'grapheme'});
  let offset = 0;
  const lines = source.split('\n').map((raw, index) => {
    const text = raw.endsWith('\r') ? raw.slice(0, -1) : raw;
    const start = offset;
    const end = start + Buffer.byteLength(text);
    let column = 0;
    const cells = [...segmenter.segment(text)].map(({segment, index}) => {
      const from = start + Buffer.byteLength(text.slice(0, index));
      const to = from + Buffer.byteLength(segment);
      const width = segment === '\t' ? 4 - column % 4 : segment === '界' ? 2 : 1;
      const cell = [from, to, 20 + column * 12, width * 12];
      column += width;
      return cell;
    });
    offset += Buffer.byteLength(raw) + 1;
    return {line: index + 1, start, end, y: 10 + 24 * index, height: 24, cells};
  });
  return {geometry: {width: 400, height: 30 + 24 * lines.length, lines}};
}

function item(source, fallback, annotations = [], plugin) {
  return {language: 'test', id: 'case', kind: 'gold', source, annotations,
    fallback: {spans: fallback}, plugin};
}

function annotation(start, end, role, text) {
  return {start, end, role, ...(text === undefined ? {} : {text})};
}

test('same expected role is marked in every context, including wrong or missing colors', () => {
  const source = 'const x = x;';
  const result = buildMarks(item(source,
    [[0, 5, 'keyword'], [6, 7, 'variable']],
    [annotation(6, 7, 'variable', 'x'), annotation(10, 11, 'variable', 'x')],
    {status: 'ok', spans: [[0, 5, 'keyword'], [6, 7, 'variable'], [10, 11, 'function']]}), rendered(source));

  assert.deepEqual(result.gold.map(mark => [mark.id, mark.role, mark.text, mark.rects]), [
    ['gold-0', 'variable', 'x', [{line: 1, x: 92, y: 10, width: 12, height: 24}]],
    ['gold-1', 'variable', 'x', [{line: 1, x: 140, y: 10, width: 12, height: 24}]],
  ]);
  assert.deepEqual(result.gold[0].fallback, {roles: ['variable'], match: true});
  assert.deepEqual(result.gold[0].plugin, {roles: ['variable'], match: true});
  assert.deepEqual(result.gold[1].fallback, {roles: [null], match: false});
  assert.deepEqual(result.gold[1].plugin, {roles: ['function'], match: false});
  assert.deepEqual(result.observed.map(mark => [mark.start, mark.end, mark.role]), [
    [0, 5, 'keyword'], [6, 7, 'variable'], [10, 11, 'function'],
  ]);
});

test('observed range union merges overlaps and exact duplicates, not adjacent repeated tokens', () => {
  const source = 'abcdef';
  const result = buildMarks(item(source, [[0, 2, 'type'], [2, 4, 'type'], [4, 6, 'type']], [], {
    status: 'ok', spans: [[1, 3, 'type'], [3, 4, 'type'], [4, 6, 'function']],
  }), rendered(source));
  assert.deepEqual(result.observed.map(mark => [mark.start, mark.end, mark.role]), [
    [0, 4, 'type'], [4, 6, 'function'], [4, 6, 'type'],
  ]);
  assert.deepEqual(result.observed[0].fallback, {roles: ['type'], match: true});
  assert.deepEqual(result.observed[0].plugin, {roles: [null, 'type'], match: false});
  assert.deepEqual(result.observed[1].fallback, {roles: ['type'], match: false});
  assert.deepEqual(result.observed[1].plugin, {roles: ['function'], match: true});
  assert.deepEqual(result.observed[2].plugin, {roles: ['function'], match: false});

  const repeated = buildMarks(item('abcd', [[0, 2, 'function'], [2, 4, 'function']], [], {
    status: 'ok', spans: [[0, 2, 'function'], [2, 4, 'function']],
  }), rendered('abcd'));
  assert.equal(repeated.observed.length, 2);
  assert.deepEqual(repeated.observed.map(mark => mark.id), ['observed-0', 'observed-1']);
});

test('UTF-8 ranges circle the whole visual grapheme, split across CRLF, and include tab width', () => {
  const source = 'a e\u0301界\r\n\tz';
  const result = buildMarks(item(source, [
    [0, 2, null], [2, 3, 'string'], [3, 5, 'string.escape'], [5, 8, 'comment'], [10, 12, 'comment'],
  ], [annotation(3, 5, 'string.escape', '\u0301'), annotation(5, 12, 'comment', '界\r\n\tz')]), rendered(source));

  assert.deepEqual(result.gold[0].rects, [{line: 1, x: 44, y: 10, width: 12, height: 24}]);
  assert.deepEqual(result.gold[0].fallback, {roles: ['string.escape'], match: true});
  assert.deepEqual(result.gold[1].rects, [
    {line: 1, x: 56, y: 10, width: 24, height: 24},
    {line: 2, x: 20, y: 34, width: 60, height: 24},
  ]);
  assert.deepEqual(result.gold[1].fallback, {roles: ['comment'], match: true});
  assert.equal(result.gold[1].plugin, null);
});

test('an expected role matches only with full coverage, not a partial occurrence', () => {
  const source = 'thing';
  const result = buildMarks(item(source, [[0, 2, 'type'], [2, 4, null], [4, 5, 'type']], [
    annotation(0, 5, 'type'), annotation(2, 4, null),
  ], {status: 'ok', spans: [[0, 5, 'type']]}), rendered(source));

  assert.deepEqual(result.gold[0].fallback, {roles: ['type', null], match: false});
  assert.deepEqual(result.gold[0].plugin, {roles: ['type'], match: true});
  assert.deepEqual(result.gold[1].fallback, {roles: [null], match: true});
  assert.deepEqual(result.gold[1].plugin, {roles: ['type'], match: false});
});

test('explicit plain annotations remain; unavailable plugin and uncolored gaps are distinct', () => {
  const source = '?x';
  for (const plugin of [undefined, {status: 'unavailable', reason: 'not installed'}, {status: 'error', error: 'invalid query'}]) {
    const result = buildMarks(item(source, [[1, 2, 'constructor']], [annotation(0, 1, null)], plugin), rendered(source));
    assert.equal(result.gold[0].role, null);
    assert.deepEqual(result.gold[0].fallback, {roles: [null], match: true});
    assert.equal(result.gold[0].plugin, null);
    assert.equal(result.observed.length, 1);
    assert.equal(result.observed[0].role, 'constructor');
    assert.equal(result.observed[0].plugin, null);
  }
});

test('an observed role in only the plugin still produces a fallback-position mark', () => {
  const source = 'é';
  const result = buildMarks(item(source, [[0, 2, null]], [], {
    status: 'ok', spans: [[0, 2, 'module']],
  }), rendered(source));
  assert.deepEqual(result.observed[0], {
    id: 'observed-0', start: 0, end: 2, role: 'module', text: 'é',
    rects: [{line: 1, x: 20, y: 10, width: 12, height: 24}],
    fallback: {roles: [null], match: false}, plugin: {roles: ['module'], match: true},
  });
});

test('empty lines and CRLF-only ranges have no visible match or rectangle', () => {
  const source = '\r\n\r\n';
  const result = buildMarks(item(source, [], [annotation(0, 4, null)]), rendered(source));
  assert.deepEqual(result.gold[0].rects, []);
  assert.deepEqual(result.gold[0].fallback, {roles: [], match: null});
  assert.deepEqual(result.observed, []);
});

test('rejects broken byte boundaries, ordered spans, role and annotation drift', () => {
  const source = 'éx';
  const geometry = rendered(source);
  assert.throws(() => buildMarks(item(source, [[0, 1, 'type']]), geometry), /invalid UTF-8 byte range/);
  assert.throws(() => buildMarks(item(source, [[0, 3, 'type'], [2, 3, 'variable']]), geometry), /overlap/);
  assert.throws(() => buildMarks(item(source, [[0, 2, 1]]), geometry), /invalid role/);
  assert.throws(() => buildMarks(item(source, [], [annotation(0, 2, null, 'x')]), geometry), /does not match byte range/);
  const broken = rendered(source);
  broken.geometry.lines[0].cells[0][1] = 1;
  assert.throws(() => buildMarks(item(source, []), broken), /invalid UTF-8 byte range/);
});
