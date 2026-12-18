import {Buffer} from 'node:buffer';

// Offscreen rendering uses UTF-8 byte offsets, while JavaScript indexes text
// using UTF-16 code units. Keep the byte representation throughout the review.
function sourceLayout(source) {
  if (typeof source !== 'string') throw new TypeError('source must be a string');
  const bytes = Buffer.from(source, 'utf8');
  const boundaries = new Set([0]);
  const visible = [];
  let offset = 0;
  let start = 0;

  for (const character of source) {
    const end = offset + Buffer.byteLength(character);
    if (character === '\r' || character === '\n') {
      if (start < offset) visible.push({start, end: offset});
      start = end;
    }
    boundaries.add(end);
    offset = end;
  }
  if (start < offset) visible.push({start, end: offset});

  function validateRange(start, end, context, allowEmpty = false) {
    if (!Number.isInteger(start) || !Number.isInteger(end) || start > end ||
        (!allowEmpty && start === end) || !boundaries.has(start) || !boundaries.has(end)) {
      throw new RangeError(`${context}: invalid UTF-8 byte range ${start}..${end}`);
    }
  }

  return {bytes, visible, validateRange};
}

function validateRole(role, context) {
  if (role !== null && (typeof role !== 'string' || !role.length)) {
    throw new TypeError(`${context}: invalid role ${JSON.stringify(role)}`);
  }
}

function readSpans(spans, context, validateRange) {
  if (!Array.isArray(spans)) throw new TypeError(`${context}: spans must be an array`);
  let previousEnd = 0;
  return spans.map((span, index) => {
    if (!Array.isArray(span) || span.length !== 3) {
      throw new TypeError(`${context}: invalid span at index ${index}`);
    }
    const [start, end, role] = span;
    validateRange(start, end, `${context} span ${index}`);
    validateRole(role, `${context} span ${index}`);
    if (start < previousEnd) throw new RangeError(`${context}: spans are unordered or overlap at index ${index}`);
    previousEnd = end;
    return {start, end, role};
  });
}

function validateGeometry(geometry, validateRange) {
  if (!geometry || !Array.isArray(geometry.lines)) throw new TypeError('geometry.lines must be an array');
  const dimension = value => Number.isFinite(value) && value >= 0;
  if (!dimension(geometry.width) || !dimension(geometry.height)) throw new RangeError('invalid image dimensions');
  let previous = {line: 0, end: 0};

  for (const row of geometry.lines) {
    const {line, start, end, y, height, cells} = row;
    const context = `geometry line ${line}`;
    validateRange(start, end, context, true);
    if (!Number.isInteger(line) || line <= previous.line || start < previous.end ||
        !dimension(y) || !dimension(height) || !Array.isArray(cells)) {
      throw new RangeError(`${context}: invalid line geometry or ordering`);
    }
    let cellEnd = start;
    for (const cell of cells) {
      if (!Array.isArray(cell) || cell.length !== 4) throw new TypeError(`${context}: invalid cell`);
      const [from, to, x, width] = cell;
      validateRange(from, to, `${context} cell`);
      if (from < cellEnd || to > end || !dimension(x) || !dimension(width)) {
        throw new RangeError(`${context}: invalid cell geometry or ordering`);
      }
      cellEnd = to;
    }
    previous = {line, end};
  }
}

// Find the first non-overlapping interval whose end lies beyond a byte offset.
function firstAfterEnd(intervals, offset) {
  let low = 0;
  let high = intervals.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (intervals[middle].end <= offset) low = middle + 1;
    else high = middle;
  }
  return low;
}

function actualRoles(range, spans, visible) {
  const roles = new Set();
  for (let lineIndex = firstAfterEnd(visible, range.start); lineIndex < visible.length; lineIndex++) {
    const segment = visible[lineIndex];
    if (segment.start >= range.end) break;
    let cursor = Math.max(range.start, segment.start);
    const end = Math.min(range.end, segment.end);
    for (let index = firstAfterEnd(spans, cursor); index < spans.length; index++) {
      const span = spans[index];
      if (span.start >= end) break;
      if (span.start > cursor) roles.add(null);
      roles.add(span.role);
      cursor = Math.min(end, span.end);
    }
    // Some transports omit their plain spans. Treat those gaps as plain for the
    // visual comparison; the separate scorer reports range coverage errors.
    if (cursor < end) roles.add(null);
  }
  return [...roles];
}

function engineResult(range, spans, visible) {
  const roles = actualRoles(range, spans, visible);
  return {roles, match: roles.length === 0 ? null : roles.length === 1 && roles[0] === range.role};
}

function rectangles(range, geometry) {
  const rects = [];
  for (let lineIndex = firstAfterEnd(geometry.lines, range.start); lineIndex < geometry.lines.length; lineIndex++) {
    const row = geometry.lines[lineIndex];
    if (row.start >= range.end) break;
    const selected = row.cells.filter(([start, end]) => start < range.end && end > range.start);
    if (!selected.length) continue;

    // Annotation boundaries are byte-precise, while the renderer shapes whole
    // graphemes. A partial grapheme must be circled at its complete visual cell.
    const x = Math.min(...selected.map(cell => cell[2]));
    const right = Math.max(...selected.map(cell => cell[2] + cell[3]));
    rects.push({line: row.line, x, y: row.y, width: Math.max(1, right - x), height: row.height});
  }
  return rects;
}

function observedRanges(fallback, plugin) {
  const byRole = new Map();
  for (const spans of [fallback, plugin ?? []]) {
    for (const span of spans) {
      // Plain gaps are shown in the engine comparison of every colored mark.
      // Creating a separate mark for every plain gap would mostly circle spaces.
      if (span.role === null) continue;
      if (!byRole.has(span.role)) byRole.set(span.role, []);
      byRole.get(span.role).push(span);
    }
  }

  const result = [];
  for (const [role, spans] of byRole) {
    const merged = [];
    spans.sort((a, b) => a.start - b.start || a.end - b.end);
    for (const {start, end} of spans) {
      const last = merged.at(-1);
      if (last && start < last.end) last.end = Math.max(last.end, end);
      else merged.push({start, end, role});
    }
    // Equal-role overlaps across engines are one mark. Touching spans are kept
    // separate so repeated adjacent tokens retain independently selectable marks.
    result.push(...merged);
  }

  return result.sort((a, b) => a.start - b.start || a.end - b.end ||
    (a.role < b.role ? -1 : a.role > b.role ? 1 : 0));
}

export function buildMarks(item, rendered) {
  const {bytes, visible, validateRange} = sourceLayout(item.source);
  const geometry = rendered.geometry;
  validateGeometry(geometry, validateRange);
  const fallback = readSpans(item.fallback.spans, 'fallback', validateRange);
  const plugin = item.plugin?.status === 'ok' ? readSpans(item.plugin.spans, 'plugin', validateRange) : null;

  const textAt = range => bytes.toString('utf8', range.start, range.end);
  function build(range, id) {
    return {
      id,
      start: range.start,
      end: range.end,
      role: range.role,
      text: textAt(range),
      rects: rectangles(range, geometry),
      fallback: engineResult(range, fallback, visible),
      plugin: plugin === null ? null : engineResult(range, plugin, visible),
    };
  }

  const gold = (item.annotations ?? []).map((range, index) => {
    validateRange(range.start, range.end, `annotation ${index}`);
    validateRole(range.role, `annotation ${index}`);
    if (range.text !== undefined && range.text !== textAt(range)) {
      throw new Error(`annotation ${index}: source text does not match byte range`);
    }
    return build(range, `gold-${index}`);
  });

  const observed = observedRanges(fallback, plugin).map((range, index) => build(range, `observed-${index}`));
  return {gold, observed};
}
