import {mkdirSync, writeFileSync} from 'node:fs';
import path from 'node:path';

// Geometry stays in the physical pixel coordinates of the actual offscreen PNG.
// The viewer needs marks and dimensions, but does not need the renderer's cell atlas.
export function writeViewer(outputDir, data) {
  if (data.schemaVersion !== 1 || !Array.isArray(data.cases) || !data.cases.length) {
    throw new Error('invalid visual audit data');
  }
  const embedded = {
    schemaVersion: 1,
    cases: data.cases.map(item => ({
      language: item.language,
      id: item.id,
      kind: item.kind,
      geometry: {width: item.geometry.width, height: item.geometry.height},
      panels: item.panels,
      marks: item.marks,
    })),
  };
  // Keep even script-looking source fragments in the JSON data, never in HTML.
  const json = JSON.stringify(embedded).replace(/[<>&\u2028\u2029]/g, character =>
    `\\u${character.charCodeAt(0).toString(16).padStart(4, '0')}`);
  mkdirSync(outputDir, {recursive: true});
  writeFileSync(path.join(outputDir, 'index.html'), DOCUMENT.replace('AUDIT_DATA_PLACEHOLDER', () => json), 'utf8');
}

const DOCUMENT = String.raw`<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Loog · 语法高亮视觉审计</title>
<style>
  :root {
    color-scheme: light;
    font: 14px/1.5 "Segoe UI", "Microsoft YaHei", system-ui, sans-serif;
    --ink: #17283d; --muted: #5d6c7b; --line: #d9e2eb; --paper: #ffffff;
    --blue: #147aaf; --good: #35a9ee; --bad: #ef4056; --diff: #ec9423;
  }
  * { box-sizing: border-box; }
  body { margin: 0; background: #f1f5f8; color: var(--ink); }
  button, select, input { font: inherit; }
  button, select { min-height: 35px; border: 1px solid #ccd6e1; border-radius: 7px; color: var(--ink); background: white; }
  button { padding: 5px 12px; cursor: pointer; }
  button:hover:not(:disabled) { background: #eaf4fa; border-color: #81b9d3; }
  button:disabled, select:disabled { opacity: .55; cursor: default; }
  :focus-visible { outline: 3px solid #7ac9ed; outline-offset: 2px; }
  header { background: #172b42; color: #fff; padding: 24px 32px 20px; border-bottom: 3px solid #40a8d8; }
  header > div, main { max-width: 1720px; margin: auto; }
  h1 { margin: 0 0 4px; font-size: 24px; font-weight: 650; letter-spacing: .015em; }
  header p { margin: 0; color: #c7daeb; font-size: 13px; }
  main { padding: 20px 24px 32px; }
  .card { background: var(--paper); border: 1px solid var(--line); border-radius: 10px; }
  .filters { display: grid; grid-template-columns: minmax(100px, 1fr) minmax(170px, 1.8fr) minmax(125px, 1fr) minmax(130px, 1fr) minmax(175px, 1.5fr) minmax(85px, .7fr); gap: 12px; padding: 16px; align-items: end; }
  label.control { display: flex; flex-direction: column; min-width: 0; gap: 4px; }
  label.control > span { font-size: 12px; color: var(--muted); font-weight: 600; }
  select { padding: 5px 9px; max-width: 100%; min-width: 0; }
  .toolbar { display: flex; align-items: center; flex-wrap: wrap; gap: 10px 20px; margin: 12px 5px; color: var(--muted); }
  .toggle { display: inline-flex; align-items: center; gap: 7px; color: var(--ink); white-space: nowrap; cursor: pointer; }
  input[type="checkbox"] { width: 16px; height: 16px; accent-color: var(--blue); }
  .legend { display: inline-flex; flex-wrap: wrap; align-items: center; gap: 8px 16px; font-size: 12px; }
  .legend-item { display: inline-flex; align-items: center; gap: 6px; }
  .legend-icon { flex: 0 0 auto; width: 19px; height: 12px; background: #243247; border: 2px solid var(--good); border-radius: 4px; }
  .legend-icon.bad { border-color: var(--bad); border-style: dashed; }
  .legend-icon.diff { border-color: var(--diff); border-style: dashed; }
  .metrics { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; padding: 0 0 12px; }
  .metric { padding: 9px 13px; background: white; border: 1px solid var(--line); border-radius: 8px; }
  .metric .label { color: var(--muted); font-size: 12px; display: block; }
  .metric strong { color: #223a53; font-size: 16px; display: block; overflow-wrap: anywhere; font-weight: 650; }
  .inspector { padding: 12px 16px; margin-bottom: 12px; min-height: 104px; display: grid; grid-template-columns: minmax(125px, 1fr) minmax(120px, .8fr) minmax(140px, 1fr) minmax(140px, 1fr); align-items: start; gap: 9px 20px; }
  .inspector .label { display: block; font-size: 11px; font-weight: 650; color: var(--muted); letter-spacing: .01em; }
  .inspector .value { display: block; font-family: "Cascadia Mono", Consolas, "Microsoft YaHei", monospace; font-size: 13px; overflow-wrap: anywhere; white-space: pre-wrap; margin-top: 3px; }
  .inspector .token { color: #163d66; font-weight: 650; max-height: 62px; overflow: auto; }
  .inspector .detail { color: var(--muted); font-size: 12px; margin-top: 5px; grid-column: 1 / -1; }
  .panels { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 12px; }
  .panel { min-width: 0; overflow: hidden; }
  .panel-header { min-height: 60px; padding: 10px 13px; display: flex; align-items: center; justify-content: space-between; gap: 12px; border-bottom: 1px solid var(--line); }
  .panel h2 { margin: 0; font-size: 15px; font-weight: 650; }
  .panel .sub { margin: 1px 0 0; color: var(--muted); font-size: 11px; overflow-wrap: anywhere; }
  .panel-title { min-width: 0; }
  .panel-actions { flex: 0 0 auto; display: flex; gap: 5px; }
  .panel-actions button { font-size: 12px; min-height: 30px; padding: 4px 8px; }
  .canvas-scroll { overflow: auto; max-height: clamp(370px, 68vh, 960px); background: #e7eef4; scrollbar-gutter: stable; }
  .sheet { position: relative; min-width: 1px; }
  .sheet > img { display: block; width: 100%; height: 100%; user-select: none; }
  .sheet > svg { position: absolute; inset: 0; width: 100%; height: 100%; overflow: visible; }
  .marker { cursor: crosshair; }
  .marker rect { fill: transparent; stroke: var(--mark-color, var(--good)); stroke-width: 2; vector-effect: non-scaling-stroke; }
  .marker[data-state="bad"] rect, .marker[data-state="diff"] rect { stroke-dasharray: 5 3; }
  .marker[data-state="unknown"] rect { stroke-dasharray: 2 4; }
  .marker.is-highlighted rect { stroke-width: 3.1; filter: drop-shadow(0 0 1px #111); }
  .empty-panel { padding: 32px 24px; min-height: 185px; display: flex; flex-direction: column; justify-content: center; text-align: center; color: var(--muted); }
  .empty-panel strong { color: var(--ink); font-size: 16px; margin-bottom: 5px; }
  .empty-panel p { margin: 0; overflow-wrap: anywhere; }
  .footnote { margin: 14px 4px 0; color: var(--muted); font-size: 12px; }
  .notice { display: none; position: sticky; bottom: 8px; z-index: 3; background: #e9f5fc; border: 1px solid #9bc8de; color: #214967; padding: 10px 14px; border-radius: 8px; margin: 10px 0 0; overflow-wrap: anywhere; }
  .notice.visible { display: block; }
  details { margin-top: 13px; color: var(--muted); font-size: 12px; }
  summary { cursor: pointer; font-weight: 650; color: var(--ink); }
  details p { margin: 5px 0; }
  @media (max-width: 1100px) { .filters { grid-template-columns: repeat(3, minmax(0,1fr)); } }
  @media (max-width: 720px) {
    header { padding: 16px; }
    main { padding: 12px; }
    .filters { grid-template-columns: repeat(2, minmax(0,1fr)); gap: 9px; padding: 12px; }
    .metrics { grid-template-columns: minmax(0,1fr); }
    .inspector { grid-template-columns: repeat(2, minmax(0,1fr)); }
    .panels { grid-template-columns: minmax(0,1fr); }
    .canvas-scroll { max-height: 58vh; }
    .panel-header { flex-wrap: wrap; }
  }
</style>
</head>
<body>
<header><div><h1>Loog · 语法高亮视觉审计</h1><p>真实离屏渲染图像 · 同一源码范围的角色圈选与比较</p></div></header>
<main>
  <section class="filters card" aria-label="审计筛选">
    <label class="control"><span>语言</span><select id="language"></select></label>
    <label class="control"><span>代码场景</span><select id="case"></select></label>
    <label class="control"><span>主题</span><select id="theme"></select></label>
    <label class="control"><span>标注来源</span><select id="mode"><option value="gold">独立预期标注</option><option value="observed">实际角色并集</option></select></label>
    <label class="control"><span>语法角色</span><select id="role"></select></label>
    <label class="control"><span>显示比例</span><select id="zoom"><option value="0.5">50%（默认）</option><option value="0.75">75%</option><option value="1">100%</option><option value="1.25">125%</option><option value="1.5">150%</option></select></label>
  </section>
  <div class="toolbar">
    <label class="toggle">圈选颜色 <select id="color-mode"><option value="role">按角色</option><option value="status">按结果</option></select></label>
    <label class="toggle"><input id="differences" type="checkbox"><span id="difference-label">只看错色 / 漏色</span></label>
    <label class="toggle"><input id="synchronize" type="checkbox" checked>同步滚动</label>
    <div class="legend" id="legend"></div>
  </div>
  <section id="metrics" class="metrics" aria-label="所选角色统计"></section>
  <section id="inspector" class="inspector card" aria-label="角色范围明细" aria-live="polite"></section>
  <section id="panels" class="panels" aria-label="离屏渲染结果"></section>
  <p class="footnote" id="mode-note"></p>
  <details><summary>使用说明</summary>
    <p>切换所需角色，例如变量、类型或函数，同一角色在这个代码场景里的各个范围都会圈出。点击或悬停任一轮廓可查看源码位置、预期角色和两种引擎实际报告的角色；点击会将其固定，并定位到另一侧相同位置。</p>
    <p>截图本身由 Loog 离屏渲染；圈选是独立的 SVG 描边，不改原图的代码颜色。按角色着色时，同一角色始终采用相同的轮廓色，虚线表示不符合独立预期或两引擎存在角色差异。也可以按结果选择蓝/红/橙等轮廓。实际角色并集的差异需要独立标注验证。</p>
    <p>每边都可导出带当前圈选的独立 PNG 或 SVG。浏览器限制读取本地图片时会提示选取该面板原始 PNG；选取后导出的图像无需外部资源。</p>
  </details>
  <div class="notice" id="notice" role="status"></div>
  <input type="file" id="export-file" accept="image/png,.png" hidden>
</main>
<script id="audit-data" type="application/json">AUDIT_DATA_PLACEHOLDER</script>
<script>
'use strict';
const DATA = JSON.parse(document.getElementById('audit-data').textContent);
const NS = 'http://www.w3.org/2000/svg';
const ROLE_NAMES = {
  keyword:'关键字', function:'函数', 'function.method':'方法', type:'类型', 'type.builtin':'内置类型',
  variable:'变量', 'variable.parameter':'参数', property:'属性', constant:'常量', string:'字符串',
  'string.escape':'转义序列', 'string.regex':'正则表达式', comment:'注释', 'comment.documentation':'文档注释',
  number:'数值', operator:'运算符', punctuation:'标点', tag:'标签', attribute:'属性名',
  'constant.builtin':'内置常量', 'variable.builtin':'内置变量', 'function.builtin':'内置函数',
  'function.macro':'宏', constructor:'构造函数', module:'模块', plain:'普通文本（无角色）'
};
const ROLES = Object.keys(ROLE_NAMES);
const PRIORITY = ['function', 'variable', 'type', 'function.method', 'variable.parameter', 'constructor', 'property', 'keyword', 'tag'];
const STATE_COLORS = {good:'#35a9ee', bad:'#ef4056', diff:'#ec9423', unknown:'#9caab9'};
const byId = id => document.getElementById(id);
const fields = ['language', 'case', 'theme', 'mode', 'role', 'zoom', 'color-mode', 'differences', 'synchronize'];
const controls = Object.fromEntries(fields.map(id => [id, byId(id)]));
const view = {current:null, mode:'gold', role:'', selected:[], pinned:null, hovered:null, panels:[], synchronizing:false};
const kindNames = {normal:'常规',edge:'边界',embedded:'嵌入',recovery:'错误恢复',rich:'扩展展示',stress:'压力测试',representative:'代表性完整源码'};

function element(name, cls, text) {
  const node = document.createElement(name);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
}
function svgElement(name, attributes) {
  const node = document.createElementNS(NS, name);
  for (const key of Object.keys(attributes || {})) node.setAttribute(key, String(attributes[key]));
  return node;
}
function roleKey(role) { return role == null ? 'plain' : role; }
function rolesText(result) {
  if (!result) return '未测量';
  if (!Array.isArray(result.roles) || !result.roles.length) return '—';
  return result.roles.map(role => role == null ? 'plain（无颜色角色）' : role).join(' + ');
}
function setOptions(select, choices, preferred) {
  select.replaceChildren(...choices.map(choice => {
    const option = element('option', '', choice.label);
    option.value = choice.value;
    option.disabled = !!choice.disabled;
    return option;
  }));
  if (choices.some(choice => choice.value === preferred && !choice.disabled)) select.value = preferred;
  else {
    const first = choices.find(choice => !choice.disabled);
    if (first) select.value = first.value;
  }
}
function panelRecord(item, engine) { return item.panels[engine] || null; }
function panelAvailable(item, engine) { return panelRecord(item, engine)?.status === 'ok'; }
function knownEngines(item) { return ['fallback','plugin'].filter(engine => panelAvailable(item, engine)); }
function engineName(engine) { return engine === 'fallback' ? '兜底高亮' : 'Tree-sitter 插件'; }
function sameRoles(first, second) {
  if (!first || !second) return false;
  return first.roles.length === second.roles.length && first.roles.every((role, index) => role === second.roles[index]);
}
function observedDifference(mark) {
  if (!mark.fallback || !mark.plugin) return false;
  return mark.fallback.match !== mark.plugin.match || !sameRoles(mark.fallback, mark.plugin);
}
function markHasError(mark) {
  return knownEngines(view.current).some(engine => mark[engine]?.match === false);
}
function isIssue(mark) { return view.mode === 'gold' ? markHasError(mark) : observedDifference(mark); }
function markState(mark, engine) {
  const measured = mark[engine];
  if (!measured) return 'unknown';
  if (view.mode === 'gold') return measured.match === false ? 'bad' : measured.match === true ? 'good' : 'unknown';
  return observedDifference(mark) ? 'diff' : 'good';
}
function marksForMode(mode) { return (view.current.marks[mode] || []).filter(mark => mark.rects.length); }
function marksForCurrentMode() { return marksForMode(view.mode); }
function currentRoleLabel() { return view.role === 'all' ? '全部角色' : (ROLE_NAMES[view.role] || view.role) + ' · ' + view.role; }
function caseLabel(item) { return item.id + ' · ' + (kindNames[item.kind] || item.kind); }
function visibleRole(marks, preferred) {
  const present = new Set(marks.map(mark => roleKey(mark.role)));
  if (preferred && (present.has(preferred) || preferred === 'all')) return preferred;
  const counts = Object.create(null);
  for (const mark of marks) counts[roleKey(mark.role)] = (counts[roleKey(mark.role)] || 0) + 1;
  // Prefer a role with repeated occurrences, especially the declaration/reference roles.
  return PRIORITY.find(role => counts[role] > 1) || Object.keys(counts).sort((a, b) => counts[b] - counts[a])[0] || 'all';
}

function refreshCases() {
  const matches = DATA.cases.filter(item => item.language === controls.language.value);
  const preferred = controls.case.value || matches.find(item => item.kind === 'normal' && panelAvailable(item, 'plugin'))?.id || matches.find(item => item.marks.gold?.length && panelAvailable(item, 'plugin'))?.id || matches.find(item => item.kind === 'normal')?.id || matches[0]?.id;
  setOptions(controls.case, matches.map(item => ({value:item.id, label:caseLabel(item)})), preferred);
  refreshCase();
}
function refreshCase() {
  view.current = DATA.cases.find(item => item.language === controls.language.value && item.id === controls.case.value);
  if (!view.current) throw new Error('case not found');
  view.pinned = null;
  view.hovered = null;
  const availableGold = marksForMode('gold').length > 0;
  const availableObserved = marksForMode('observed').length > 0;
  setOptions(controls.mode, [
    {value:'gold',label:'独立预期标注',disabled:!availableGold},
    {value:'observed',label:'实际角色并集',disabled:!availableObserved},
  ], controls.mode.value);
  view.mode = controls.mode.value;
  const themes = [...new Set(knownEngines(view.current).flatMap(engine => Object.keys(panelRecord(view.current, engine).images || {})))];
  setOptions(controls.theme, themes.map(theme => ({value:theme,label:theme === 'aura-dark' ? 'Aura 深色' : theme === 'aura-light' ? 'Aura 浅色' : theme})), controls.theme.value || 'aura-dark');
  refreshRoles();
  renderPanels();
}
function refreshRoles() {
  const preferred = controls.role.value;
  view.mode = controls.mode.value;
  const marks = marksForCurrentMode();
  const counts = new Map();
  for (const mark of marks) {
    const role = roleKey(mark.role);
    counts.set(role, (counts.get(role) || 0) + 1);
  }
  const additional = [...counts.keys()].filter(role => !ROLES.includes(role));
  const roles = [...ROLES, ...additional];
  setOptions(controls.role, [{value:'all',label:'全部角色 · ' + marks.length,disabled:!marks.length}, ...roles.map(role => ({
    value:role, label:(ROLE_NAMES[role] || role) + ' · ' + role + ' (' + (counts.get(role) || 0) + ')', disabled:!counts.has(role),
  }))], visibleRole(marks, preferred));
  view.role = controls.role.value;
  const canCompare = view.mode === 'gold' || panelAvailable(view.current, 'plugin');
  controls.differences.disabled = !canCompare;
  if (!canCompare) controls.differences.checked = false;
  byId('difference-label').textContent = view.mode === 'gold' ? '只看错色 / 漏色' : '只看引擎差异';
  controls.synchronize.disabled = !panelAvailable(view.current, 'plugin');
  updateLegend();
}
function updateLegend() {
  const legend = byId('legend');
  legend.replaceChildren();
  function add(cls, label, color) {
    const item = element('span', 'legend-item');
    const icon = element('span', 'legend-icon ' + cls);
    if (color) icon.style.borderColor = color;
    item.append(icon, element('span', '', label));
    legend.append(item);
  }
  if (controls['color-mode'].value === 'role') {
    const roles = [...new Set(marksForCurrentMode().filter(mark => view.role === 'all' || roleKey(mark.role) === view.role).map(mark => roleKey(mark.role)))];
    for (const role of roles) add('', ROLE_NAMES[role] || role, roleColor(role));
    if (view.mode === 'gold') add('bad', '虚线：与预期不符');
    else if (panelAvailable(view.current, 'plugin')) add('diff', '虚线：引擎角色差异');
  } else if (view.mode === 'gold') { add('', '实际角色吻合预期'); add('bad', '实际角色与预期不符'); }
  else if (panelAvailable(view.current, 'plugin')) { add('', '实际角色吻合'); add('diff', '两侧实际角色有差异'); }
  else add('', '实际角色范围');
  byId('mode-note').textContent = view.mode === 'gold'
    ? '独立预期标注仅覆盖语料已标记的源码范围。实际颜色和圈出的角色错误可分别检查。'
    : '实际角色并集显示兜底与插件报告的类型。橙色圈选仅代表引擎在该范围的角色结果有差异；未安装插件的场景仅展示兜底实际结果。';
}

function renderPanels() {
  const container = byId('panels');
  container.replaceChildren();
  view.panels = [];
  const item = view.current;
  for (const engine of ['fallback', 'plugin']) {
    const panel = element('article', 'panel card');
    const header = element('div', 'panel-header');
    const title = element('div', 'panel-title');
    const record = panelRecord(item, engine);
    title.append(element('h2', '', engineName(engine)), element('p', 'sub', engine === 'fallback' ? '内置语言描述与兜底高亮结果' : record?.grammar ? 'grammar: ' + record.grammar : '已安装语言包的真实语法高亮结果'));
    header.append(title);
    panel.append(header);
    const imagePath = record?.status === 'ok' ? record.images?.[controls.theme.value] : null;
    if (!imagePath) {
      const empty = element('div', 'empty-panel');
      empty.append(element('strong', '', record?.status === 'error' ? '插件高亮执行失败' : record?.status === 'ok' ? '所选主题暂无图像' : '插件未测量或不可用'),
        element('p', '', record?.error || record?.reason || (record?.status === 'ok' ? '请切换主题。' : '未提供可用语言包；此场景没有插件比较结论。')));
      panel.append(empty);
      container.append(panel);
      continue;
    }
    const exportButton = element('button', '', '导出圈选 SVG');
    exportButton.type = 'button';
    exportButton.disabled = true;
    const exportPngButton = element('button', '', '导出 PNG');
    exportPngButton.type = 'button';
    exportPngButton.disabled = true;
    const actions = element('div', 'panel-actions');
    actions.append(exportButton, exportPngButton);
    header.append(actions);
    const scroll = element('div', 'canvas-scroll');
    const sheet = element('div', 'sheet');
    const img = element('img');
    img.alt = item.language + ' ' + item.id + ' ' + engineName(engine) + '，真实离屏渲染';
    const overlay = svgElement('svg', {viewBox:'0 0 ' + item.geometry.width + ' ' + item.geometry.height, 'aria-label':'语法角色圈选'});
    sheet.append(img, overlay);
    scroll.append(sheet);
    panel.append(scroll);
    container.append(panel);
    const entry = {engine, record, scroll, sheet, img, overlay, imagePath, exportButton, exportPngButton, geometryValid:true};
    view.panels.push(entry);
    img.addEventListener('load', () => {
      if (img.naturalWidth !== item.geometry.width || img.naturalHeight !== item.geometry.height) {
        entry.geometryValid = false;
        showNotice('图像尺寸与标注几何不一致：' + entry.imagePath);
        overlay.replaceChildren();
        return;
      }
      exportButton.disabled = false;
      exportPngButton.disabled = false;
    });
    img.addEventListener('error', () => showNotice('无法加载离屏渲染图像：' + imagePath));
    img.src = imagePath;
    exportButton.addEventListener('click', () => exportPanel(entry, 'svg'));
    exportPngButton.addEventListener('click', () => exportPanel(entry, 'png'));
    scroll.addEventListener('scroll', () => syncScroll(entry));
  }
  resizeSheets();
  renderMarkers();
}

function resizeSheets() {
  const zoom = Number(controls.zoom.value);
  for (const entry of view.panels) {
    entry.sheet.style.width = (view.current.geometry.width * zoom) + 'px';
    entry.sheet.style.height = (view.current.geometry.height * zoom) + 'px';
  }
}
function syncScroll(origin) {
  if (!controls.synchronize.checked || view.synchronizing) return;
  view.synchronizing = true;
  for (const entry of view.panels) if (entry !== origin) {
    entry.scroll.scrollLeft = origin.scroll.scrollLeft;
    entry.scroll.scrollTop = origin.scroll.scrollTop;
  }
  requestAnimationFrame(() => { view.synchronizing = false; });
}
function shape(rect, attributes) {
  const width = rect.width, height = rect.height;
  return svgElement('rect', {x:rect.x-1,y:rect.y+1,width:width+2,height:Math.max(2,height-2),rx:Math.max(1,Math.min(width/2,height/3,7)),...attributes});
}
function roleColor(role) {
  const index = ROLES.indexOf(role);
  if (index < 0 || role === 'plain') return '#9caab9';
  const hue = Math.round((index * 137.508 + 195) % 360);
  return 'hsl(' + hue + ' 78% ' + (controls.theme.value === 'aura-light' ? '39' : '66') + '%)';
}
function markColor(mark, state) {
  return controls['color-mode'].value === 'role' ? roleColor(roleKey(mark.role)) : STATE_COLORS[state];
}
function renderMarkers() {
  view.role = controls.role.value;
  const marks = marksForCurrentMode().filter(mark => view.role === 'all' || roleKey(mark.role) === view.role);
  view.selected = controls.differences.checked ? marks.filter(isIssue) : marks;
  if (!view.selected.some(mark => mark.id === view.pinned)) view.pinned = null;
  view.hovered = null;
  for (const entry of view.panels) {
    if (!entry.geometryValid) continue;
    const fragment = document.createDocumentFragment();
    for (const mark of view.selected) {
      const state = markState(mark, entry.engine);
      const group = svgElement('g', {class:'marker','data-id':mark.id,'data-state':state,role:'button',tabindex:'0','aria-label':mark.text + ' · ' + roleKey(mark.role) + ' · ' + rolesText(mark[entry.engine])});
      group.style.setProperty('--mark-color', markColor(mark, state));
      const title = svgElement('title');
      title.textContent = mark.text + '\n' + (view.mode === 'gold' ? '预期：' : '所选实际类型：') + roleKey(mark.role) + '\n兜底：' + rolesText(mark.fallback) + '\n插件：' + rolesText(mark.plugin);
      group.append(title, ...mark.rects.map(rect => shape(rect)));
      group.addEventListener('pointerenter', () => { view.hovered = mark.id; renderInspector(mark); highlightGroups(); });
      group.addEventListener('pointerleave', () => { view.hovered = null; showPinned(); });
      group.addEventListener('focus', () => { view.hovered = mark.id; renderInspector(mark); highlightGroups(); });
      group.addEventListener('blur', () => { view.hovered = null; showPinned(); });
      group.addEventListener('click', () => pinMark(mark, entry));
      group.addEventListener('keydown', event => {
        if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); pinMark(mark, entry); }
      });
      fragment.append(group);
    }
    entry.overlay.replaceChildren(fragment);
  }
  renderMetrics(marks);
  updateLegend();
  showPinned();
}
function highlightGroups() {
  const selected = view.hovered || view.pinned;
  for (const entry of view.panels) for (const group of entry.overlay.querySelectorAll('.marker')) {
    group.classList.toggle('is-highlighted', group.dataset.id === selected);
  }
}
function pinMark(mark, origin) {
  view.pinned = mark.id;
  renderInspector(mark);
  highlightGroups();
  if (!mark.rects.length) return;
  const box = mark.rects[0];
  const zoom = Number(controls.zoom.value);
  for (const entry of view.panels) {
    if (entry === origin) continue;
    const x = box.x * zoom, y = box.y * zoom;
    if (x < entry.scroll.scrollLeft || x + box.width * zoom > entry.scroll.scrollLeft + entry.scroll.clientWidth) {
      entry.scroll.scrollLeft = Math.max(0, x - entry.scroll.clientWidth * 0.25);
    }
    if (y < entry.scroll.scrollTop || y + box.height * zoom > entry.scroll.scrollTop + entry.scroll.clientHeight) {
      entry.scroll.scrollTop = Math.max(0, y - entry.scroll.clientHeight * 0.25);
    }
  }
}
function showPinned() {
  const mark = view.selected.find(item => item.id === view.pinned);
  renderInspector(mark || null);
  highlightGroups();
}
function inspectorField(label, value, cls) {
  const field = element('div');
  field.append(element('span', 'label', label), element('span', 'value ' + (cls || ''), value));
  return field;
}
function renderInspector(mark) {
  const container = byId('inspector');
  if (!mark) {
    container.replaceChildren(inspectorField('语法范围','悬停或点击圈选'), inspectorField('所选角色', currentRoleLabel()), inspectorField('兜底实际角色','—'), inspectorField('插件实际角色', panelAvailable(view.current,'plugin') ? '—' : '未测量'), element('div','detail','当前显示 ' + view.selected.length + ' 个语法范围。'));
    return;
  }
  const location = mark.rects.length ? [...new Set(mark.rects.map(rect => rect.line))].join(', ') + ' 行' : '源码范围';
  const verdict = view.mode === 'gold'
    ? (markHasError(mark) ? '存在与预期不同的角色' : '已测引擎角色吻合预期')
    : (!mark.plugin ? '插件未测量' : observedDifference(mark) ? '两侧实际角色有差异' : '两侧角色列表一致');
  container.replaceChildren(
    inspectorField(location + ' · UTF-8 [' + mark.start + ', ' + mark.end + ')', mark.text || '（空）','token'),
    inspectorField(view.mode === 'gold' ? '独立预期角色' : '选中的实际角色', roleKey(mark.role)),
    inspectorField('兜底实际角色', rolesText(mark.fallback)),
    inspectorField('插件实际角色', rolesText(mark.plugin)),
    element('div','detail',verdict + ' · ' + (view.pinned === mark.id ? '已固定' : '点击可固定并定位到另一侧')),
  );
}
function metric(label, value) {
  const box = element('div','metric');
  box.append(element('span','label',label), element('strong','',value));
  return box;
}
function renderMetrics(marks) {
  const items = [metric('语法范围', view.selected.length + ' / ' + marks.length + ' · ' + (view.mode === 'gold' ? '独立预期' : '实际并集'))];
  if (view.mode === 'gold') {
    for (const engine of ['fallback','plugin']) {
      const label = engineName(engine);
      if (!panelAvailable(view.current, engine)) { items.push(metric(label, '未测量')); continue; }
      const good = marks.filter(mark => mark[engine]?.match === true).length;
      const bad = marks.filter(mark => mark[engine]?.match === false).length;
      items.push(metric(label, good + ' 吻合 · ' + bad + ' 不符'));
    }
  } else {
    const both = panelAvailable(view.current, 'plugin');
    items.push(metric('兜底选中角色范围', marks.filter(mark => mark.fallback?.match === true).length + ' 个'));
    items.push(metric(both ? '插件选中角色范围 / 差异' : '插件', both ? marks.filter(mark => mark.plugin?.match === true).length + ' 个 · ' + marks.filter(observedDifference).length + ' 处差异' : '未测量'));
  }
  byId('metrics').replaceChildren(...items);
}

function showNotice(message) {
  const node = byId('notice');
  node.textContent = message;
  node.classList.toggle('visible', !!message);
}
function currentExport(entry) {
  const colorMode = controls['color-mode'].value;
  const selected = view.selected.map(mark => ({role:roleKey(mark.role),rects:mark.rects,state:markState(mark,entry.engine),color:markColor(mark,markState(mark,entry.engine))}));
  const legend = colorMode === 'role'
    ? [...new Map(selected.map(mark => [mark.role, {label:(ROLE_NAMES[mark.role] || mark.role) + ' / ' + mark.role,color:mark.color}])).values()]
    : [...new Map(selected.map(mark => [mark.state, {label:({good:'吻合 / 角色存在',bad:'与预期不符',diff:'引擎角色差异',unknown:'未确定'})[mark.state],color:mark.color}])).values()];
  return {
    language:view.current.language, id:view.current.id, mode:view.mode, role:currentRoleLabel(), roleKey:view.role,
    theme:controls.theme.value, engine:entry.engine, sourcePath:entry.imagePath,
    width:view.current.geometry.width,height:view.current.geometry.height,
    colorMode, legend, selected,
  };
}
function exportLegend(request) {
  const columns = Math.max(1, Math.floor((request.width - 24) / 205));
  const columnWidth = (request.width - 24) / columns;
  const rows = Math.ceil(request.legend.length / columns);
  const top = Math.max(10, Math.min(18, Math.floor(request.width / 65))) * 2 + 32;
  const entries = request.legend.map((entry,index) => ({...entry,x:12+index%columns*columnWidth,y:top+Math.floor(index/columns)*20,maxWidth:columnWidth-26}));
  return {band:top+rows*20+14,entries,statusY:top+rows*20,status:request.mode==='gold'?'实线：吻合预期  ·  虚线：角色不符':'实线：角色一致/存在  ·  虚线：引擎结果差异'};
}
function exportPanel(entry, format) {
  const request = currentExport(entry);
  const download = dataUrl => format === 'png' ? downloadPng(request, dataUrl) : downloadSvg(request, dataUrl);
  try {
    const canvas = document.createElement('canvas');
    canvas.width = request.width;
    canvas.height = request.height;
    const context = canvas.getContext('2d');
    context.drawImage(entry.img, 0, 0, request.width, request.height);
    const imageData = canvas.toDataURL('image/png');
    if (!imageData.startsWith('data:image/png;')) throw new Error('The local image could not be read');
    download(imageData);
  } catch (error) {
    // A local file image can taint the canvas. Request the specific PNG via
    // FileReader on this same click, which keeps export working offline.
    const input = byId('export-file');
    const fileName = request.sourcePath.split(/[\\/]/).pop();
    showNotice('浏览器限制了本地图像读取。请选择本面板原始 PNG：' + request.sourcePath + '，将导出 ' + format.toUpperCase() + '。');
    input.value = '';
    input.onchange = () => {
      const file = input.files?.[0];
      if (!file) return;
      if (file.name !== fileName) {
        showNotice('文件名与当前面板不匹配。需要：' + fileName + '。请重新点击导出。');
        return;
      }
      const reader = new FileReader();
      reader.onerror = () => showNotice('读取 PNG 失败，请重新尝试导出。');
      reader.onload = () => {
        const dataUrl = reader.result;
        const image = new Image();
        image.onerror = () => showNotice('PNG 无法解码，未导出。');
        image.onload = () => {
          if (image.naturalWidth !== request.width || image.naturalHeight !== request.height) {
            showNotice('所选 PNG 尺寸与标注图不匹配，未导出。');
            return;
          }
          if (typeof dataUrl === 'string' && dataUrl.startsWith('data:image/png;')) download(dataUrl);
          else showNotice('所选文件不是 PNG，未导出。');
        };
        image.src = dataUrl;
      };
      reader.readAsDataURL(new Blob([file], {type:'image/png'}));
    };
    input.click();
  }
}
function exportName(request, extension) {
  return [request.language,request.id,request.theme,request.engine,request.mode,request.roleKey].join('--') + '.' + extension;
}
function downloadBlob(request, extension, blob) {
  if (!blob) {showNotice('无法生成下载图像，请重新尝试。');return;}
  const url = URL.createObjectURL(blob);
  const link = element('a');
  link.href = url;
  link.download = exportName(request, extension);
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url),1000);
  showNotice('已生成独立 ' + extension.toUpperCase() + '：' + link.download);
}
function downloadPng(request, dataUrl) {
  const image = new Image();
  image.onerror = () => showNotice('未能读取原始图像，无法导出 PNG。');
  image.onload = () => {
    const legend = exportLegend(request);
    const band = legend.band;
    const canvas = document.createElement('canvas');
    canvas.width = request.width;
    canvas.height = request.height + band;
    const context = canvas.getContext('2d');
    context.fillStyle = '#172b42';
    context.fillRect(0, 0, request.width, band);
    const fontSize = Math.max(10, Math.min(18, Math.floor(request.width / 65)));
    context.font = '600 ' + fontSize + 'px Segoe UI, Microsoft YaHei, sans-serif';
    context.fillStyle = '#ffffff';
    context.fillText(request.language + ' / ' + request.id + ' · ' + engineName(request.engine), 12, fontSize + 9, request.width - 24);
    context.font = Math.max(10, fontSize - 1) + 'px Segoe UI, Microsoft YaHei, sans-serif';
    context.fillStyle = '#c7daeb';
    context.fillText((request.mode === 'gold' ? '独立预期' : '实际角色并集') + ' · ' + request.role + ' · ' + request.selected.length + ' 处', 12, fontSize * 2 + 17, request.width - 24);
    context.font = '12px Segoe UI, Microsoft YaHei, sans-serif';
    for (const entry of legend.entries) {
      context.fillStyle = entry.color;
      context.fillRect(entry.x,entry.y-9,13,10);
      context.fillStyle = '#e1ebf5';
      context.fillText(entry.label,entry.x+19,entry.y,entry.maxWidth);
    }
    context.fillStyle = '#c7daeb';
    context.fillText(legend.status,12,legend.statusY,request.width-24);
    context.drawImage(image, 0, band, request.width, request.height);
    for (const mark of request.selected) for (const rect of mark.rects) {
      context.strokeStyle = mark.color;
      context.lineWidth = 2.2;
      context.setLineDash(mark.state === 'bad' || mark.state === 'diff' ? [7,4] : mark.state === 'unknown' ? [3,4] : []);
      context.beginPath();
      const x = rect.x - 1, y = rect.y + band + 1, width = rect.width + 2, height = Math.max(2, rect.height - 2);
      if (context.roundRect) context.roundRect(x,y,width,height,Math.max(1,Math.min(rect.width/2,rect.height/3,7)));
      else context.rect(x,y,width,height);
      context.stroke();
    }
    canvas.toBlob(blob => downloadBlob(request, 'png', blob), 'image/png');
  };
  image.src = dataUrl;
}
function downloadSvg(request, dataUrl) {
  const legend = exportLegend(request);
  const band = legend.band;
  const root = svgElement('svg', {width:request.width,height:request.height+band,viewBox:'0 0 '+request.width+' '+(request.height+band)});
  root.append(svgElement('rect',{width:request.width,height:band,fill:'#172b42'}));
  const fontSize = Math.max(10, Math.min(18, Math.floor(request.width / 65)));
  const title = svgElement('text',{x:12,y:fontSize+9,fill:'#ffffff','font-size':fontSize,'font-family':'Segoe UI, Microsoft YaHei, sans-serif'});
  title.textContent = request.language + ' / ' + request.id + ' · ' + engineName(request.engine);
  const subtitle = svgElement('text',{x:12,y:fontSize*2+17,fill:'#c7daeb','font-size':Math.max(10,fontSize-1),'font-family':'Segoe UI, Microsoft YaHei, sans-serif'});
  subtitle.textContent = (request.mode === 'gold' ? '独立预期' : '实际角色并集') + ' · ' + request.role + ' · ' + request.selected.length + ' 处';
  root.append(title, subtitle, svgElement('image',{x:0,y:band,width:request.width,height:request.height,href:dataUrl}));
  for (const entry of legend.entries) {
    const label = svgElement('text',{x:entry.x+19,y:entry.y,fill:'#e1ebf5','font-size':12,'font-family':'Segoe UI, Microsoft YaHei, sans-serif'});
    label.textContent=entry.label;
    root.append(svgElement('rect',{x:entry.x,y:entry.y-9,width:13,height:10,fill:entry.color}),label);
  }
  const status = svgElement('text',{x:12,y:legend.statusY,fill:'#c7daeb','font-size':12,'font-family':'Segoe UI, Microsoft YaHei, sans-serif'});
  status.textContent=legend.status;
  root.append(status);
  const outlines = svgElement('g',{transform:'translate(0 '+band+')',fill:'none'});
  for (const mark of request.selected) for (const rect of mark.rects) {
    const attrs = {stroke:mark.color,'stroke-width':2.2};
    if (mark.state === 'bad' || mark.state === 'diff') attrs['stroke-dasharray'] = '7 4';
    if (mark.state === 'unknown') attrs['stroke-dasharray'] = '3 4';
    outlines.append(shape(rect,attrs));
  }
  root.append(outlines);
  const contents = new XMLSerializer().serializeToString(root);
  downloadBlob(request, 'svg', new Blob([contents],{type:'image/svg+xml;charset=utf-8'}));
}

const languages = [...new Set(DATA.cases.map(item => item.language))].sort((a,b) => a.localeCompare(b,'en'));
const paired = DATA.cases.find(item => panelAvailable(item,'plugin') && item.marks.gold?.length) || DATA.cases.find(item => panelAvailable(item,'plugin'));
setOptions(controls.language, languages.map(language => ({value:language,label:language})), paired?.language || (languages.includes('java') ? 'java' : languages[0]));
controls.language.addEventListener('change', refreshCases);
controls.case.addEventListener('change', refreshCase);
controls.mode.addEventListener('change', () => {view.pinned=null;refreshRoles();renderMarkers();});
controls.theme.addEventListener('change', renderPanels);
controls.role.addEventListener('change', () => {view.pinned=null;renderMarkers();});
controls['color-mode'].addEventListener('change', renderMarkers);
controls.zoom.addEventListener('change', resizeSheets);
controls.differences.addEventListener('change', renderMarkers);
refreshCases();
</script>
</body>
</html>`;
