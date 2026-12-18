import assert from 'node:assert/strict';
import test from 'node:test';
import {
  compileCase, distribution, emptyScore, inspectSpans, measureTheme,
  mergeScores, rates, scoreCase, summarize,
} from './score.mjs';

function fixture(segments, id = 'test') {
  return compileCase('test', {id, kind: 'normal', segments});
}

function spans(parts) {
  let offset = 0;
  return parts.map(([role, text]) => {
    const end = offset + Buffer.byteLength(text);
    const span = [offset, end, role];
    offset = end;
    return span;
  });
}

test('compiled annotations and measurements use UTF-8 ranges and Unicode scalars', () => {
  const source = ['前', ['keyword', 'let'], '\r\n', ['variable', '猫🐈'], '\r\n', [null, '尾']];
  const item = compileCase('test', {id: 'multibyte', kind: 'edge', segments: source}, 'grammar-id');
  assert.equal(item.source, '前let\r\n猫🐈\r\n尾');
  assert.equal(item.grammar, 'grammar-id');
  assert.deepEqual(item.annotations, [
    {start: 3, end: 6, role: 'keyword', text: 'let'},
    {start: 8, end: 15, role: 'variable', text: '猫🐈'},
    {start: 17, end: 20, role: null, text: '尾'},
  ]);
  const result = scoreCase(item, [
    [0, 3, null], [3, 6, 'keyword'], [8, 15, 'variable'], [17, 20, null],
  ]);
  assert.deepEqual(result.structuralErrors, []);
  assert.deepEqual(result.errors, []);
  assert.equal(result.score.units, 3);
  assert.equal(result.score.exact, 3);
  assert.equal(result.score.positive, 2);
  assert.equal(result.score.negative, 1);
  assert.equal(result.score.chars, 6);
  assert.equal(result.score.charsCorrect, 6);
  assert.deepEqual(result.coverage, {visible: 7, colored: 5, coloredRatio: 5 / 7});
});

test('multiline annotations have equal results with tiled or omitted line endings', () => {
  const item = fixture([['comment', '//甲\r\n乙']]);
  const perLine = scoreCase(item, [[0, 5, 'comment'], [7, 10, 'comment']]);
  const wholeDocument = scoreCase(item, [[0, 10, 'comment']]);
  assert.deepEqual(perLine, wholeDocument);
  assert.equal(perLine.score.chars, 4);
  assert.equal(perLine.score.exact, 1);
  assert.deepEqual(perLine.structuralErrors, []);
  const points = inspectSpans(item.source, [[0, 5, 'comment'], [7, 10, 'comment']]).points;
  const last = points.at(-1);
  assert.deepEqual([last.start, last.end, last.line, last.column], [7, 10, 2, 1]);
});

test('fixtures reject unsupported roles, invalid cases and linebreak-only labels', () => {
  assert.throws(() => fixture([['made.up', 'a']]), /invalid segment/);
  assert.throws(() => fixture([['keyword', '\r\n']]), /invalid segment/);
  assert.throws(() => fixture([['keyword', '']]), /invalid segment/);
  assert.throws(() => fixture(['ordinary text']), /empty sample or annotations/);
  assert.throws(() => fixture([['keyword', 123]]), /invalid segment/);
  assert.throws(() => fixture([['keyword', 'a']], '../invalid'), /invalid case/);
  assert.throws(() => compileCase('test', {id: 'valid', kind: 'invalid', segments: [['keyword', 'a']]}), /invalid case/);
});

test('exact, wrong-role, missing, extra and mixed partial labels have separate counts', () => {
  const item = fixture([
    ['keyword', 'let'], '|', ['variable', 'name'], '|', ['number', '42'], '|',
    ['string', 'abc'], '|', ['function', 'call'], '|', [null, '-'], '|',
    [null, 'plain'], '|', ['variable', 'xy'],
  ]);
  const result = scoreCase(item, spans([
    ['keyword', 'let'], [null, '|'], ['type', 'name'], [null, '|42|'],
    ['string', 'a'], [null, 'bc|'], ['string', 'c'], ['type', 'a'], [null, 'll|'],
    ['operator', '-'], [null, '|plain|'], ['variable', 'x'], ['type', 'y'],
  ]));
  assert.deepEqual(result.structuralErrors, []);
  const score = result.score;
  assert.deepEqual([
    score.units, score.exact, score.positive, score.negative, score.negativeWrong,
    score.wrongRole, score.missing, score.partial, score.extra,
  ], [8, 2, 6, 2, 1, 1, 1, 3, 1]);
  assert.deepEqual([score.chars, score.charsCorrect], [24, 10]);
  assert.deepEqual(result.errors.map(error => error.category), [
    'wrongRole', 'missing', 'partial', 'partial', 'extra', 'partial',
  ]);
  assert.deepEqual(result.errors[0], {
    language: 'test', case: 'test', kind: 'normal', line: 1, column: 5,
    start: 4, end: 8, text: 'name', expected: 'variable', observed: ['type'],
    category: 'wrongRole', correctCharacters: 0, totalCharacters: 4,
  });
  assert.deepEqual(result.errors[3].observed, ['string', 'type', null]);
  assert.deepEqual(result.errors[5].observed, ['variable', 'type']);
  assert.deepEqual(score.roles.keyword, {tp: 1, fp: 0, fn: 0});
  assert.deepEqual(score.roles.variable, {tp: 0, fp: 0, fn: 2});
  assert.deepEqual(score.roles.number, {tp: 0, fp: 0, fn: 1});
  assert.deepEqual(score.roles.string, {tp: 0, fp: 1, fn: 1});
  assert.deepEqual(score.roles.type, {tp: 0, fp: 3, fn: 0});
  assert.deepEqual(score.roles.function, {tp: 0, fp: 0, fn: 1});
  assert.deepEqual(score.roles.operator, {tp: 0, fp: 1, fn: 0});
  assert.deepEqual(score.charRoles.variable, {tp: 1, fp: 0, fn: 5});
  assert.deepEqual(score.charRoles.string, {tp: 1, fp: 1, fn: 2});
  assert.deepEqual(score.charRoles.type, {tp: 0, fp: 6, fn: 0});
  assert.equal(score.confusion.function.string, 1);
  assert.equal(score.confusion.function.type, 1);
  assert.equal(score.confusion.function.plain, 2);
  assert.equal(score.confusion.plain.plain, 5);
  assert.equal(score.confusion.plain.operator, 1);
});

test('invalid output tuples, order, byte boundaries and roles are reported', () => {
  const item = fixture([['keyword', 'A'], ['variable', '猫'], [null, 'B']]);
  const invalid = [
    [0, 1, 'keyword'],
    [1, 2, 'variable'],        // end splits the UTF-8 scalar
    [1, 4, 'unknown'],         // outside the canonical role vocabulary
    [0, 1, 'number'],          // overlaps the first accepted span
    [1, 1, null],              // empty range
    [1, 6, null],              // exceeds the source length
    [1.5, 4, 'type'],          // non-integral byte offset
    [1, 4],                    // malformed tuple
    [4, 5, null],
  ];
  const result = scoreCase(item, invalid);
  assert.equal(result.structuralErrors.length, 8);
  assert.deepEqual(result.structuralErrors.at(-1), {reason: 'uncovered non-linebreak characters', count: 1});
  assert.deepEqual(result.coverage, {visible: 3, colored: 1, coloredRatio: 1 / 3});
  assert.equal(result.score.missing, 1);
  assert.deepEqual(result.errors[0].observed, [null]);
  assert.equal(result.errors[0].text, '猫');
});

test('constructor is a regular role in both directions of the confusion matrix', () => {
  const item = fixture([['constructor', 'Widget'], ['constructor', 'Gizmo'], ['type', 'Box'], [null, 'z']]);
  const result = scoreCase(item, spans([
    ['constructor', 'Widget'], ['type', 'Gizmo'], ['constructor', 'Box'], ['constructor', 'z'],
  ]));
  const matrix = result.score.confusion;
  assert.equal(Object.hasOwn(matrix, 'constructor'), true);
  assert.equal(Object.hasOwn(matrix.constructor, 'constructor'), true);
  assert.equal(matrix.constructor.constructor, 6);
  assert.equal(matrix.constructor.type, 5);
  assert.equal(matrix.type.constructor, 3);
  assert.equal(matrix.plain.constructor, 1);
  assert.deepEqual(result.score.roles.constructor, {tp: 1, fp: 2, fn: 1});
  const merged = mergeScores([result.score, result.score]);
  assert.equal(merged.confusion.constructor.constructor, 12);
  assert.equal(merged.confusion.constructor.type, 10);
  assert.equal(merged.confusion.type.constructor, 6);
  assert.equal(merged.confusion.plain.constructor, 2);
  assert.deepEqual(merged.roles.constructor, {tp: 2, fp: 4, fn: 2});
});

test('aggregation sums counts before computing micro and macro classification rates', () => {
  const a = scoreCase(fixture([['keyword', 'x'], ['variable', 'y']]), [[0, 1, 'keyword'], [1, 2, null]]).score;
  const b = scoreCase(fixture([['variable', 'z'], [null, 'q'], ['keyword', 'k']]), [
    [0, 1, 'type'], [1, 2, 'operator'], [2, 3, 'keyword'],
  ]).score;
  const total = summarize(mergeScores([a, b]));
  assert.equal(total.units, 5);
  assert.equal(total.exact, 2);
  assert.equal(total.exactAccuracy, 0.4);
  assert.equal(total.characterAccuracy, 0.4);
  assert.equal(total.negativeErrorRate, 1);
  const {tp, fp, fn, precision, recall, f1, macroF1} = total.classification;
  assert.deepEqual({tp, fp, fn, precision, recall, f1, macroF1}, {
    tp: 2, fp: 2, fn: 2, precision: 0.5, recall: 0.5, f1: 0.5, macroF1: 0.25,
  });
  assert.equal(total.basic.f1, 0.8);
  assert.equal(total.basic.macroF1, 0.5);
  assert.equal(total.complex.f1, 0);
  assert.equal(total.complex.macroF1, 0);
  assert.equal(total.characterClassification.f1, 0.5);
  assert.equal(total.confusion.keyword.keyword, 2);
  assert.equal(total.confusion.variable.plain, 1);
  assert.equal(total.confusion.variable.type, 1);
  assert.equal(total.confusion.plain.operator, 1);
  assert.equal(a.units, 2);
  assert.equal(b.units, 3);
});

test('undefined denominators and absent roles stay null', () => {
  assert.deepEqual(rates({tp: 0, fp: 0, fn: 0}), {
    tp: 0, fp: 0, fn: 0, precision: null, recall: null, f1: null,
  });
  const summary = summarize(emptyScore());
  assert.equal(summary.exactAccuracy, null);
  assert.equal(summary.characterAccuracy, null);
  assert.equal(summary.negativeErrorRate, null);
  assert.equal(summary.classification.f1, null);
  assert.equal(summary.classification.macroF1, null);
});

test('timing distributions use nearest-rank percentiles independently of input order', () => {
  const input = [40, 10, 30, 20];
  assert.deepEqual(distribution(input), {samples: 4, min: 10, p50: 20, p95: 40, p99: 40, max: 40});
  assert.deepEqual(input, [40, 10, 30, 20]);
  assert.deepEqual(distribution([0]), {samples: 1, min: 0, p50: 0, p95: 0, p99: 0, max: 0});
  for (const invalid of [[], [NaN], [Infinity], [-1]]) {
    assert.throws(() => distribution(invalid), /invalid timing samples/);
  }
});

test('foreground and background contrast use linear sRGB and include constructor normally', () => {
  const dark = measureTheme({background: '#000000', plain: '#FFFFFF', roles: {
    constructor: '#777777', variable: '#666666', comment: '#000000',
  }});
  const light = measureTheme({background: '#FFFFFF', plain: '#000000', roles: {comment: '#FFFFFF'}});
  assert.equal(dark.roles.plain.contrast, 21);
  assert.equal(light.roles.plain.contrast, 21);
  assert.equal(dark.roles.comment.contrast, 1);
  assert.equal(light.roles.comment.contrast, 1);
  assert.ok(Math.abs(dark.roles.constructor.contrast - 4.6895) < 0.0001);
  assert.ok(dark.roles.variable.contrast < 4.5);
  assert.deepEqual(dark.below4_5, ['variable', 'comment']);
  assert.deepEqual(light.below4_5, ['comment']);
  assert.throws(() => measureTheme({background: '#000', plain: '#ffffff', roles: {}}), /invalid colour/);
});
