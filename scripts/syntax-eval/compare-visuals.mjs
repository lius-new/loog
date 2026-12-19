import {readFileSync, writeFileSync, copyFileSync, mkdirSync} from 'node:fs';
import path from 'node:path';

if (process.argv.length !== 5) throw new Error('Usage: node scripts/syntax-eval/compare-visuals.mjs BEFORE_VISUAL_DIR AFTER_VISUAL_DIR OUT_DIR');
const [beforeDir, afterDir, outputDir] = process.argv.slice(2).map(value => path.resolve(value));
const read = folder => JSON.parse(readFileSync(path.join(folder, 'visual-data.json'), 'utf8'));
const before = read(beforeDir);
const after = read(afterDir);
if (before.metadata.requestSha256 !== after.metadata.requestSha256) throw new Error('Different visual source requests');
const language = after.cases[0]?.language;
if (!language || !/^[A-Za-z0-9_.+-]+$/.test(language) || after.cases.some(item => item.language !== language)) {
  throw new Error('Expected a visual review for a single language');
}
const title = {shell: 'Bash', c: 'C', cmake: 'CMake', cpp: 'C++', csharp: 'C#', css: 'CSS'}[language] ?? language;
mkdirSync(path.join(outputDir, 'images'), {recursive: true});
const cases = after.cases.map(item => {
  const original = before.cases.find(c => c.id === item.id && c.language === item.language);
  if (!original || original.source !== item.source || original.panels.plugin.grammar !== item.panels.plugin.grammar ||
      JSON.stringify(original.geometry) !== JSON.stringify(item.geometry)) {
    throw new Error(`Unmatched geometry: ${item.id}`);
  }
  const oldMarks = new Map(original.marks.gold.map(mark => [mark.id, mark]));
  const marks = item.marks.gold.map(mark => {
    const old = oldMarks.get(mark.id);
    if (!old || old.start !== mark.start || old.end !== mark.end || old.role !== mark.role) throw new Error(`Unmatched mark ${mark.id}`);
    return {role: mark.role, text: mark.text, rects: mark.rects, fallback: old.fallback, before: old.plugin, after: mark.plugin};
  });
  const panels = {};
  for (const [key, dir, panel] of [['fallback', beforeDir, original.panels.fallback],
    ['before', beforeDir, original.panels.plugin], ['after', afterDir, item.panels.plugin]]) {
    if (panel.status !== 'ok') throw new Error(`Missing panel for ${item.id}`);
    panels[key] = Object.fromEntries(Object.entries(panel.images).map(([theme, imageFile]) => {
      const target = `images/${item.id}-${key}-${theme}.png`;
      copyFileSync(path.join(dir, imageFile), path.join(outputDir, target));
      return [theme, target];
    }));
  }
  return {id: item.id, kind: item.kind, width: item.geometry.width, height: item.geometry.height, marks, panels};
});

const data = JSON.stringify(cases).replaceAll('<', '\\u003c');
writeFileSync(path.join(outputDir, 'index.html'), `<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>${title} 语法高亮三方对照</title>
<style>
*{box-sizing:border-box}body{margin:0;background:#eef1f5;color:#213042;font:14px/1.5 "Segoe UI","Microsoft YaHei",sans-serif}
header{position:sticky;top:0;z-index:2;padding:18px 24px;background:#fff;box-shadow:0 1px 6px #c7d0db}
h1{font-size:21px;margin:0 0 12px} .controls{display:flex;flex-wrap:wrap;gap:12px;align-items:center}
label{display:flex;gap:6px;align-items:center}select{font:inherit;border:1px solid #a8b5c4;border-radius:5px;padding:5px;background:white;color:inherit}
.legend{margin-top:10px;display:flex;gap:18px;align-items:center}.legend b{font-weight:600}.ok{color:#10724d}.bad{color:#cc2c3f}
#comparison{padding:20px;overflow:auto;display:flex;align-items:flex-start;gap:14px;height:calc(100vh - 140px)}
.panel{border:1px solid #bac7d5;border-radius:6px;overflow:hidden;flex:none;background:white;box-shadow:0 1px 4px #cbd4dc}
.panel-title{position:sticky;top:0;z-index:1;padding:9px 12px;background:#fff;display:flex;justify-content:space-between;gap:12px;border-bottom:1px solid #d6dde6;font-weight:600}
.image{position:relative}.image img{display:block;width:100%;height:auto}.image svg{position:absolute;inset:0;width:100%;height:100%}
rect{fill:none;stroke-width:2.5;vector-effect:non-scaling-stroke;pointer-events:all}rect.good{stroke:#21bc85}rect.error{stroke:#ff5264}
</style></head><body>
<header><h1>${title} · 兜底 / 原版插件 / 调整后插件</h1><div class="controls">
<label>代码文件<select id="case"></select></label><label>主题<select id="theme"><option value="aura-dark">Aura Dark</option><option value="aura-light">Aura Light</option></select></label>
<label>角色<select id="role"></select></label><label>范围<select id="scope"><option value="all">全部匹配角色</option><option value="before-errors">原版错误</option><option value="after-errors">调整后仍有错误</option></select></label>
<label><input type="checkbox" id="outlines" checked>显示圈</label>
<label>缩放 <input id="zoom" type="range" min="35" max="100" step="5" value="45"><span id="zoom-text">45%</span></label>
</div><div class="legend"><span><b class="ok">绿圈</b> 命中期望角色</span><span><b class="bad">红圈</b> 角色异常</span><span>悬停圆圈查看期望及实际角色。横向滚动浏览同一完整代码的三个原生离屏图。</span></div></header>
<main id="comparison"></main><script>
const cases=${data};
const el=id=>document.getElementById(id);
const caseSelect=el('case'),roleSelect=el('role'),theme=el('theme'),scope=el('scope'),outlines=el('outlines'),zoom=el('zoom'),comparison=el('comparison');
const titles={fallback:'兜底高亮',before:'原版插件',after:'调整后插件'};
for(const item of cases) caseSelect.add(new Option(item.id==='rich'?'rich（复杂样例）':item.id,item.id));
caseSelect.value=(cases.find(item=>item.kind==='representative')||cases[0]).id;
const current=()=>cases.find(item=>item.id===caseSelect.value);
const roleName=role=>role??'plain';
function suggestedRole(item){const counts=new Map();for(const mark of item.marks){if(mark.role!==null&&!mark.before.match&&mark.after.match)counts.set(mark.role,(counts.get(mark.role)||0)+1)}return [...counts].sort((a,b)=>b[1]-a[1])[0]?.[0]||'variable'}
function updateRoles(){const selected=roleSelect.value||suggestedRole(current());roleSelect.replaceChildren(new Option('全部角色','*'));for(const role of [...new Set(current().marks.map(mark=>roleName(mark.role)))].sort())roleSelect.add(new Option(role,role));roleSelect.value=[...roleSelect.options].some(o=>o.value===selected)?selected:'*'}
function render(){const item=current(),role=roleSelect.value,scale=Number(zoom.value)/100;const scrollTop=comparison.scrollTop,scrollLeft=comparison.scrollLeft;el('zoom-text').textContent=zoom.value+'%';comparison.replaceChildren();
const marks=item.marks.filter(mark=>(role==='*'||roleName(mark.role)===role)&&(scope.value==='all'||(scope.value==='before-errors'&&!mark.before.match)||(scope.value==='after-errors'&&!mark.after.match)));
for(const [key,label] of Object.entries(titles)){const panel=document.createElement('section');panel.className='panel';panel.style.width=Math.round(item.width*scale)+'px';
const title=document.createElement('div');title.className='panel-title';const name=document.createElement('span');name.textContent=label;const count=document.createElement('span');const hits=marks.filter(mark=>mark[key].match).length;count.textContent=hits+'/'+marks.length;title.append(name,count);
const image=document.createElement('div');image.className='image';const img=document.createElement('img');img.src=item.panels[key][theme.value];img.alt=label+' '+item.id;img.width=item.width;img.height=item.height;image.append(img);
const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');svg.setAttribute('viewBox','0 0 '+item.width+' '+item.height);
for(const mark of outlines.checked?marks:[]) for(const r of mark.rects){const rect=document.createElementNS(svg.namespaceURI,'rect');const h=Math.min(r.height,34);for(const [attr,value]of Object.entries({x:r.x-2,y:r.y+(r.height-h)/2,width:r.width+4,height:h,rx:Math.min(h/2,12),class:mark[key].match?'good':'error'}))rect.setAttribute(attr,value);
const tooltip=document.createElementNS(svg.namespaceURI,'title');tooltip.textContent='L'+r.line+' '+mark.text+' | 期望 '+roleName(mark.role)+' | 实际 '+mark[key].roles.map(roleName).join(', ');rect.append(tooltip);svg.append(rect)}image.append(svg);panel.append(title,image);comparison.append(panel)}
comparison.scrollTop=scrollTop;comparison.scrollLeft=scrollLeft}
caseSelect.addEventListener('change',()=>{updateRoles();comparison.scrollTop=0;render()});for(const control of [roleSelect,theme,scope,outlines])control.addEventListener('change',render);zoom.addEventListener('input',render);updateRoles();render();
</script></body></html>\n`);
