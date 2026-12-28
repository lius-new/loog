//! AI Elements, in the order shadcn/ui lists them. Every page rests until a
//! button plays it: what streams here is scripted.

use loog_render::desktop::{File, Request};
use loog_render::{Canvas, Rect, Role};
use loog_ui::agent::{self as ai, Frame, Line, Status, Subagent, Suite, Task, Test, Thought, Todo, Tool, ToolState};
use loog_ui::forms::{self, ButtonStyle, Entry, Size, Variant};
use loog_ui::icons::Icon;
use loog_ui::kit::{self, SMALL};
use loog_ui::rich;
use loog_ui::surfaces::Menu;
use loog_ui::thread::{self as th, Act, Piece, Prompt, PromptAct, TreeEntry};
use loog_ui::{id, part, Behaviour, Node, Ui};

/// The tag of the file dialog the prompt opens.
pub const ATTACH: u32 = 7;

const MODELS: &[Menu] = &[
    Menu::Radio("Sonnet 5.6", "ai.model", 0),
    Menu::Radio("Opus 5.6", "ai.model", 1),
    Menu::Radio("Haiku 5.5", "ai.model", 2),
];
const EFFORTS: &[Menu] =
    &[Menu::Radio("低", "ai.effort", 1), Menu::Radio("中", "ai.effort", 0), Menu::Radio("高", "ai.effort", 2)];

/// A box `x` along and `y` down the page, mirrored when reading from the right.
fn spot(ui: &Ui, area: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    kit::flip(ui, Rect::new(area.x + x, area.y + y, w, h), area)
}

/// The column the examples sit in.
fn column(ui: &Ui, area: Rect, y: f32, w: f32) -> Rect {
    spot(ui, area, 0.0, y, w.min(area.w), (area.h - y).max(0.0))
}

/// A line that says what happened, read out as well as shown.
fn said(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect, y: f32, text: &str) {
    let r = Rect::new(area.x, area.y + y, area.w, 18.0);
    kit::label(c, ui, r, SMALL, ui.theme.muted_foreground, text);
    if !text.is_empty() {
        ui.add(Node::new(part(id("said"), y as usize), Role::Text, text, r, Behaviour::Still));
    }
}

fn small(c: &mut Canvas<'_>, ui: &mut Ui, name: &str, at: Rect) -> bool {
    let style = ButtonStyle { size: Size::Sm, variant: Variant::Outline, ..Default::default() };
    forms::button(c, ui, id(name), at, name, style)
}

/// Starts the script under `key` from the beginning.
fn start(c: &mut Canvas<'_>, ui: &mut Ui, key: &str) {
    ui.set_number(id(key), ui.time as f32 + 1.0);
    c.animate();
}

/// Seconds since the script under `key` started, up to `total`; none if it has
/// not been played. Frames are asked for only while it runs.
fn clock(c: &mut Canvas<'_>, ui: &Ui, key: &str, total: f32) -> Option<f32> {
    let start = ui.number(id(key));
    if start == 0.0 {
        return None;
    }
    let passed = (ui.time - f64::from(start - 1.0)) as f32;
    if passed < total {
        c.animate();
    }
    Some(passed.min(total))
}

/// The button that plays a page's script, at the top right.
fn replay(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect, key: &str) {
    let at = spot(ui, area, area.w - 90.0, 0.0, 90.0, 30.0);
    if small(c, ui, "重放", at) {
        start(c, ui, key);
    }
}

/// As much of `text` as has arrived after `seconds` at `rate` characters each.
fn arrived(text: &str, seconds: f32, rate: f32) -> &str {
    let count = (seconds.max(0.0) * rate) as usize;
    text.char_indices().nth(count).map_or(text, |(end, _)| &text[..end])
}

// ---- Chain of Thought -------------------------------------------------------------

pub fn chain_of_thought(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    replay(c, ui, area, "cot");
    let t = clock(c, ui, "cot", 4.0).unwrap_or(4.0);
    let all = [
        Thought { title: "搜索了图片优化的缓存", sources: &["nextjs.org", "vercel.com"], ..Default::default() },
        Thought { title: "读了部署日志", detail: "优化阶段耗时 3 分 52 秒。", ..Default::default() },
        Thought { title: "对比了缓存键", detail: "缓存键里带着提交哈希，每次部署都失效。", ..Default::default() },
    ];
    let shown = ((t / 1.2) as usize + 1).min(all.len());
    let mut steps = all[..shown].to_vec();
    if t < 4.0 {
        steps.last_mut().expect("a step").status = Status::Running;
    }
    let title = if t < 4.0 { "正在研究" } else { "研究了 3 步" };
    let mut y = ai::chain_of_thought(c, ui, id("cot.run"), column(ui, area, 0.0, 560.0), title, &steps);
    if t >= 4.0 {
        y += 8.0;
        let text = "图片优化要花近四分钟，因为它的缓存键包含提交哈希。改用图片目录的内容哈希作为键即可。";
        let x = column(ui, area, y, 560.0).x;
        rich::paragraph(c, ui, id("cot.answer"), x, area.y + y, 560.0, 14.0, ui.theme.foreground, text);
    }
}

// ---- Chat ---------------------------------------------------------------------

const QUESTION: &str = "部署为什么要这么久？";
const THINKING: &str = "先看各阶段的耗时，再看优化阶段为什么没有命中缓存。";
const LOG: &str = "install   18s\nbuild     41s\noptimize  232s\nupload    12s";
const ANSWER: &str = "**图片优化**是瓶颈：\n\n- 缓存键包含提交哈希\n- 每次部署都重新处理全部图片\n\n把键改成 `public/images` 的内容哈希就行。";

/// What was sent on the chat page, oldest first.
fn sent(ui: &Ui) -> Vec<String> {
    ui.text(id("chat.sent")).split('\u{1e}').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// One scripted reply, `t` seconds in. Returns its height.
fn scripted_reply(c: &mut Canvas<'_>, ui: &mut Ui, of: u64, x: f32, y: f32, w: f32, t: f32) -> f32 {
    let at = |y: f32| Rect::new(x, y, w, 400.0);
    let thought = arrived(THINKING, t, 30.0);
    let mut used = ai::reasoning(c, ui, part(of, 1), at(y), thought, t < 1.2, if t < 1.2 { 0.0 } else { 1.0 });
    if t >= 1.2 {
        let running = t < 2.2;
        let state = if running { ToolState::Running } else { ToolState::Done };
        let tool = Tool { what: "读取部署日志", input: "deploy --log last", output: if running { "" } else { LOG }, state };
        used += ai::tool(c, ui, part(of, 2), at(y + used), tool).0;
    }
    if t >= 2.2 {
        used += 6.0;
        let text = arrived(ANSWER, t - 2.2, 40.0);
        used += rich::markdown(c, ui, part(of, 3), x, y + used, w, text);
    }
    used
}

/// How long a scripted reply takes to arrive.
fn reply_seconds() -> f32 {
    2.2 + ANSWER.chars().count() as f32 / 40.0
}

pub fn chat(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let w = 640.0f32.min(area.w);
    let messages = sent(ui);
    let total = reply_seconds();
    let t = clock(c, ui, "chat.clock", total);
    let busy = !messages.is_empty() && t.is_some_and(|t| t < total);
    let field = id("chat.prompt");
    let bottom = th::prompt_height(c, ui, field, w, 0);
    let view = spot(ui, area, 0.0, 0.0, w, area.h - bottom - 46.0);
    th::thread(c, ui, id("chat.thread"), view, |ui, c, x, y, w| {
        let (mut used, mut anchor) = (0.0, 0.0);
        used += th::user_turn(c, ui, id("chat.first"), Rect::new(x, y, w, 0.0), QUESTION).0;
        used += scripted_reply(c, ui, id("chat.first.reply"), x, y + used, w, total) + 12.0;
        for (i, message) in messages.iter().enumerate() {
            // The newest question settles near the top, a little of what was
            // before it still in sight.
            anchor = (used - 40.0).max(0.0);
            let turn = part(id("chat.turn"), i);
            used += th::user_turn(c, ui, turn, Rect::new(x, y + used, w, 0.0), message).0;
            let seconds = if i + 1 == messages.len() { t.unwrap_or(total) } else { total };
            used += scripted_reply(c, ui, part(turn, 40), x, y + used, w, seconds) + 12.0;
        }
        (used, anchor)
    });
    let prompts = ["怎么改缓存键？", "能快多少？", "给我看日志"];
    let at = spot(ui, area, 0.0, view.h + 4.0, w, 38.0);
    let picked = th::suggestions(c, ui, id("chat.suggest"), at, &prompts).1.map(|i| prompts[i].to_string());
    let prompt = Prompt { placeholder: "问点什么…", files: &[], busy, models: MODELS, efforts: EFFORTS };
    let (_, act) = th::prompt_input(c, ui, field, Rect::new(at.x, at.y + 42.0, w, bottom), prompt);
    let message = match act {
        Some(PromptAct::Send(text)) => Some(text),
        Some(PromptAct::Stop) => {
            // Stopped where it is: the script jumps to its end.
            ui.set_number(id("chat.clock"), 0.0);
            c.animate();
            None
        }
        Some(PromptAct::Attach) => {
            c.request(Request::OpenFile { tag: ATTACH, multiple: true, filters: Vec::new() });
            None
        }
        _ => None,
    };
    if let Some(text) = message.or(picked.filter(|_| !busy)) {
        let mut all = messages;
        all.push(text);
        ui.set_text(id("chat.sent"), &all.join("\u{1e}"));
        start(c, ui, "chat.clock");
    }
}

// ---- Checkpoint ----------------------------------------------------------------

pub fn checkpoint(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    const TURNS: [(&str, &str); 3] = [
        ("把 Button 改名叫 Action。", "已在 `components/ui/button.tsx` 里把 Button 改名为 Action。"),
        ("按钮页的文字也改掉。", "按钮页现在写的是 Action。"),
        ("再把首页的链接更新一下。", "首页的链接指向了新名字。"),
    ];
    let kept = TURNS.len() - (ui.number(id("cp.dropped")) as usize).min(TURNS.len() - 1);
    let w = 560.0f32.min(area.w);
    let mut y = area.y;
    for (i, (ask, answer)) in TURNS.iter().take(kept).enumerate() {
        let turn = part(id("cp"), i);
        let x = column(ui, area, 0.0, w).x;
        y += th::user_turn(c, ui, turn, Rect::new(x, y, w, 0.0), ask).0;
        y += rich::markdown(c, ui, part(turn, 40), x, y, w, answer) + 4.0;
        let text = format!("检查点 {}", i + 1);
        let (h, restore) = th::checkpoint(c, ui, part(turn, 41), Rect::new(x, y, w, 0.0), &text);
        y += h + 8.0;
        if restore {
            // That turn stays; every later one goes.
            ui.set_number(id("cp.dropped"), (TURNS.len() - 1 - i) as f32);
            c.animate();
        }
    }
    said(c, ui, area, y - area.y, &format!("还有 {kept} 轮"));
    let at = spot(ui, area, 0.0, y - area.y + 26.0, 100.0, 30.0);
    if small(c, ui, "还原示例", at) {
        ui.set_number(id("cp.dropped"), 0.0);
        c.animate();
    }
}

// ---- Confirmation -------------------------------------------------------------

pub fn confirmation(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    // 0 not yet asked for, 1 approved, 2 denied.
    let answer = ui.number(id("ok.answer")) as u8;
    let t = clock(c, ui, "ok.clock", 1.5).unwrap_or(0.0);
    let at = column(ui, area, 0.0, 560.0);
    let state = match answer {
        1 if t < 1.5 => ToolState::Running,
        1 => ToolState::Done,
        2 => ToolState::Denied,
        _ => ToolState::Asking,
    };
    let output = if state == ToolState::Done { "已删除 dist（214 个文件）" } else { "" };
    let tool = Tool { what: "清理构建目录", input: "rm -rf dist", output, state };
    let (h, answered) = ai::tool(c, ui, id("ok.tool"), at, tool);
    if let Some(yes) = answered {
        ui.set_number(id("ok.answer"), if yes { 1.0 } else { 2.0 });
        start(c, ui, "ok.clock");
    }
    let again = spot(ui, area, 0.0, h + 16.0, 100.0, 30.0);
    if small(c, ui, "再问一次", again) {
        ui.set_number(id("ok.answer"), 0.0);
        c.animate();
    }
}

// ---- Context -------------------------------------------------------------------

pub fn context(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let turns = ui.number(id("ctx.turns")) as u32;
    let (input, output) = (38_200 + turns * 12_400, 4_100 + turns * 1_900);
    said(c, ui, area, 0.0, "把指针停在圆环上看明细");
    let x = if ui.rtl { area.x + area.w } else { area.x };
    th::context_meter(c, ui, id("ctx"), x, area.y + 30.0, input, output, 200_000);
    let more = spot(ui, area, 110.0, 29.0, 100.0, 30.0);
    if small(c, ui, "再聊一轮", more) && turns < 10 {
        ui.set_number(id("ctx.turns"), (turns + 1) as f32);
        c.animate();
    }
}

// ---- File Tree -----------------------------------------------------------------

pub fn file_tree(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    const UI: &[TreeEntry<'static>] =
        &[TreeEntry { name: "button.tsx", inside: None }, TreeEntry { name: "dialog.tsx", inside: None }];
    const COMPONENTS: &[TreeEntry<'static>] =
        &[TreeEntry { name: "ui", inside: Some(UI) }, TreeEntry { name: "site-header.tsx", inside: None }];
    const APP: &[TreeEntry<'static>] =
        &[TreeEntry { name: "layout.tsx", inside: None }, TreeEntry { name: "page.tsx", inside: None }];
    const ROOT: &[TreeEntry<'static>] = &[
        TreeEntry { name: "app", inside: Some(APP) },
        TreeEntry { name: "components", inside: Some(COMPONENTS) },
        TreeEntry { name: "package.json", inside: None },
    ];
    let tree = id("tree");
    let at = column(ui, area, 0.0, 320.0);
    let h = th::file_tree(c, ui, tree, at, ROOT);
    let chosen = ui.text(part(tree, 1)).to_string();
    let now = if chosen.is_empty() { "还没有打开文件".to_string() } else { format!("打开了 {chosen}") };
    said(c, ui, area, h + 12.0, &now);
}

// ---- Inline Citation --------------------------------------------------------------

pub fn inline_citation(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let next = Piece::Source {
        title: "Loading UI and Streaming",
        url: "https://nextjs.org/docs/app/building-your-application/routing/loading-ui-and-streaming",
        quote: "Streaming lets you break the page into chunks and send them as they are ready.",
    };
    let react = Piece::Source {
        title: "Suspense",
        url: "https://react.dev/reference/react/Suspense",
        quote: "Suspense lets you display a fallback until its children have finished loading.",
    };
    let first = [Piece::Words("Next.js 把一个路由分块发送，页面不用等所有请求完成就能显示。"), next];
    let second = [
        Piece::Words("把慢的部分包在 Suspense 里，React 先发占位内容，"),
        react,
        Piece::Words("数据就绪后再把完成的 HTML 送进同一个响应。"),
        next,
    ];
    let at = column(ui, area, 4.0, 520.0);
    let h = th::cited(c, ui, id("cite.one"), at, &first);
    let below = column(ui, area, h + 20.0, 520.0);
    th::cited(c, ui, id("cite.two"), below, &second);
}

// ---- Message --------------------------------------------------------------------

pub fn message(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    const ASK: &str = "装一个 Dialog，用页头的齿轮按钮打开它。";
    const CODE: &str = "```tsx\n<DialogTrigger render={<Button size=\"icon\" />}>\n  <SettingsIcon />\n</DialogTrigger>\n```";
    let version = ui.number(id("msg.version")) as u32 + 1;
    let reply = format!(
        "把按钮包进 `DialogTrigger`，设置表单放进 `DialogContent`。\n\n{CODE}\n打开时焦点移进对话框，**Esc** 关闭。（第 {version} 版）"
    );
    let w = 560.0f32.min(area.w);
    let at = column(ui, area, 0.0, w);
    let (h, act) = th::user_turn(c, ui, id("msg.ask"), at, ASK);
    let mut y = h + 4.0;
    if act == Some(Act::Edit) {
        ui.set_text(id("msg.field"), ASK);
        c.animate();
    }
    y += rich::markdown(c, ui, id("msg.reply"), at.x, area.y + y, w, &reply) + 4.0;
    let row = column(ui, area, y, w);
    let (h, act) = th::reply_actions(c, ui, id("msg.actions"), row, &reply);
    y += h + 16.0;
    if act == Some(Act::Retry) {
        ui.set_number(id("msg.version"), version as f32);
        c.animate();
    }
    let entry = Entry { name: "消息", placeholder: "按“编辑”把上面的话放回这里", ..Default::default() };
    forms::input(c, ui, id("msg.field"), Rect::new(at.x, area.y + y, w, 34.0), entry);
}

// ---- Model Selector ------------------------------------------------------------

pub fn model_selector(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let x = if ui.rtl { area.x + area.w } else { area.x };
    th::model_selector(c, ui, id("models"), x, area.y, MODELS, EFFORTS);
    let chosen = |ui: &Ui, menu: &'static [Menu]| {
        menu.iter().find_map(|item| match *item {
            Menu::Radio(text, group, value) if ui.number(id(group)) as usize == value => Some(text),
            _ => None,
        })
    };
    let now = format!("用 {}，推理强度{}", chosen(ui, MODELS).unwrap_or(""), chosen(ui, EFFORTS).unwrap_or(""));
    said(c, ui, area, 44.0, &now);
}

// ---- Plan ---------------------------------------------------------------------

pub fn plan(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    replay(c, ui, area, "plan");
    let names = ["迁移 Dialog", "迁移 AlertDialog", "更新调用处", "跑类型检查"];
    // At rest it is half done; played, one step a second.
    let t = clock(c, ui, "plan", 4.0);
    let steps: Vec<(&str, Status)> = names
        .iter()
        .enumerate()
        .map(|(i, &name)| {
            let status = match t {
                None if i < 2 => Status::Done,
                None => Status::Waiting,
                Some(t) if t >= (i + 1) as f32 => Status::Done,
                Some(t) if t >= i as f32 => Status::Running,
                Some(_) => Status::Waiting,
            };
            (name, status)
        })
        .collect();
    let why = "两个组件换成新的底层实现，对外的属性保持不变。";
    let at = column(ui, area, 0.0, 560.0);
    ai::plan(c, ui, id("plan.run"), at, why, &steps);
}

// ---- Prompt Input -----------------------------------------------------------------

/// The names attached on the prompt page.
fn attached(ui: &mut Ui) -> Vec<String> {
    // One is there to begin with.
    if ui.number(id("prompt.begun")) == 0.0 {
        ui.set_number(id("prompt.begun"), 1.0);
        ui.set_text(id("prompt.files"), "截图.png");
    }
    ui.text(id("prompt.files")).split('\n').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// Files the dialog of the prompt came back with.
pub fn heard(ui: &mut Ui, files: &[File]) {
    let mut all = attached(ui);
    all.extend(files.iter().map(|f| f.name.clone()));
    ui.set_text(id("prompt.files"), &all.join("\n"));
}

pub fn prompt_input(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let mut files = attached(ui);
    let names: Vec<&str> = files.iter().map(String::as_str).collect();
    let o = Prompt { placeholder: "给代理发消息…", files: &names, busy: false, models: MODELS, efforts: EFFORTS };
    let at = column(ui, area, 0.0, 600.0);
    let (h, act) = th::prompt_input(c, ui, id("prompt"), at, o);
    match act {
        Some(PromptAct::Attach) => c.request(Request::OpenFile { tag: ATTACH, multiple: true, filters: Vec::new() }),
        Some(PromptAct::Remove(i)) => {
            files.remove(i);
            ui.set_text(id("prompt.files"), &files.join("\n"));
            c.animate();
        }
        Some(PromptAct::Send(text)) => {
            let said = format!("发出：{}（{} 个附件）", text.replace('\n', " ⏎ "), files.len());
            ui.set_text(id("prompt.said"), &said);
            ui.set_text(id("prompt.files"), "");
            c.animate();
        }
        _ => {}
    }
    said(c, ui, area, h + 12.0, "回车发送，Shift+回车换行");
    let last = ui.text(id("prompt.said")).to_string();
    said(c, ui, area, h + 34.0, &last);
}

// ---- Queue ---------------------------------------------------------------------

pub fn queue(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    replay(c, ui, area, "queue");
    let items = [
        ("加上深色模式变量", ""),
        ("做一个切换开关", "放在“设置 → 外观”里。"),
        ("记住上次的选择", "存进 cookie，服务端渲染时就是对的。"),
        ("检查对比度", ""),
    ];
    let t = clock(c, ui, "queue", 4.0);
    let todos: Vec<Todo<'_>> = items
        .iter()
        .enumerate()
        .map(|(i, &(title, detail))| {
            let status = match t {
                None if i < 2 => Status::Done,
                None => Status::Waiting,
                Some(t) if t >= (i + 1) as f32 => Status::Done,
                Some(t) if t >= i as f32 => Status::Running,
                Some(_) => Status::Waiting,
            };
            Todo { title, detail, status }
        })
        .collect();
    let at = column(ui, area, 0.0, 560.0);
    ai::queue(c, ui, id("queue.list"), at, &todos);
}

// ---- Reasoning -------------------------------------------------------------------

pub fn reasoning(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    const THOUGHT: &str = "瓶颈在图片优化。它的缓存键用了提交哈希，所以每次部署都要重做。\n应当改用锁文件加图片目录作为键。";
    replay(c, ui, area, "why");
    let t = clock(c, ui, "why", 3.0).unwrap_or(3.0);
    let running = t < 3.0;
    let text = arrived(THOUGHT, t, 24.0);
    let at = column(ui, area, 0.0, 560.0);
    let h = ai::reasoning(c, ui, id("why.run"), at, text, running, if running { 0.0 } else { 3.0 });
    if !running {
        let answer = "把缓存键换成锁文件和图片目录，部署可以降到两分钟以内。";
        rich::paragraph(c, ui, id("why.answer"), at.x, area.y + h + 8.0, 560.0, 14.0, ui.theme.foreground, answer);
    }
}

// ---- Sources -------------------------------------------------------------------

pub fn sources(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let text = "运行 `pnpm create astro@latest` 并按提示操作。它会搭好项目并装好依赖。";
    let x = column(ui, area, 0.0, 560.0).x;
    let h = rich::paragraph(c, ui, id("src.text"), x, area.y, 560.0, 14.0, ui.theme.foreground, text);
    let links = [
        ("Install Astro", "https://docs.astro.build/en/install-and-setup/"),
        ("Project Structure", "https://docs.astro.build/en/basics/project-structure/"),
        ("", "https://pnpm.io/cli/create"),
    ];
    let at = column(ui, area, h + 8.0, 560.0);
    ai::sources(c, ui, id("src.list"), at, &links);
}

// ---- Stack Trace -----------------------------------------------------------------

pub fn stack_trace(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let frames = [
        Frame { call: "seedUsers", place: "scripts/seed.ts:24:31", library: false },
        Frame { call: "main", place: "scripts/seed.ts:61:9", library: false },
        Frame { call: "processTicksAndRejections", place: "node:internal/process/task_queues:105:5", library: true },
        Frame { call: "PrismaClient._request", place: "node_modules/@prisma/client/runtime/library.js:121:7", library: true },
    ];
    let error = "TypeError: Cannot read properties of undefined (reading 'email')";
    let at = column(ui, area, 0.0, 620.0);
    let (h, pressed) = ai::stack_trace(c, ui, id("stack"), at, "失败：TypeError", error, &frames);
    if let Some(i) = pressed {
        ui.set_text(id("stack.open"), frames[i].place);
        c.animate();
    }
    let open = ui.text(id("stack.open")).to_string();
    if !open.is_empty() {
        said(c, ui, area, h + 12.0, &format!("打开 {open}"));
    }
}

// ---- Subagent --------------------------------------------------------------------

pub fn subagent(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    replay(c, ui, area, "sub");
    let t = clock(c, ui, "sub", 4.0).unwrap_or(4.0);
    let running = t < 4.0;
    let all = [(Icon::Search, "搜索了缓存配置"), (Icon::File, "读了 next.config.ts"), (Icon::Terminal, "运行了 du -sh public")];
    let shown = (t as usize + 1).min(all.len());
    let calls: Vec<(Icon, &str, Status)> = all[..shown]
        .iter()
        .enumerate()
        .map(|(i, &(icon, title))| (icon, title, if running && i + 1 == shown { Status::Running } else { Status::Done }))
        .collect();
    let o = Subagent {
        name: "调研代理",
        task: "查清楚为什么每次部署都要重新优化图片。",
        model: "Haiku 5.5",
        tools: &["搜索", "读取", "终端"],
        seconds: if running { 0.0 } else { 42.0 },
        calls: &calls,
        result: if running { "" } else { "缓存以提交 SHA 为键，每次部署都不命中。" },
        running,
    };
    let at = column(ui, area, 0.0, 560.0);
    ai::subagent(c, ui, id("sub.run"), at, o);
}

// ---- Suggestion ------------------------------------------------------------------

pub fn suggestion(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let short = ["解释这个报错", "写一个测试", "优化构建"];
    let long = ["这个项目用了哪些依赖？", "帮我写发布说明", "找出最慢的接口", "把组件改成深色", "生成接口文档", "检查无障碍问题"];
    let w = 520.0f32.min(area.w);
    let at = column(ui, area, 0.0, w);
    let mut picked = th::suggestions(c, ui, id("sug.short"), at, &short).1.map(|i| short[i]);
    said(c, ui, area, 48.0, "放不下时横向滚动（滚轮）");
    let below = column(ui, area, 72.0, w);
    if let (_, Some(i)) = th::suggestions(c, ui, id("sug.long"), below, &long) {
        picked = Some(long[i]);
    }
    if let Some(text) = picked {
        ui.set_text(id("sug.sent"), text);
        c.animate();
    }
    let sent = ui.text(id("sug.sent")).to_string();
    if !sent.is_empty() {
        said(c, ui, area, 124.0, &format!("发出：{sent}"));
    }
}

// ---- Task ---------------------------------------------------------------------

pub fn task(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    replay(c, ui, area, "task");
    let found = [(Icon::Search, "搜索了 metadata", Status::Done), (Icon::File, "读了 app/layout.tsx", Status::Done)];
    let first = Task { doing: "正在查找项目文件", did: "找到了项目文件", failed: "查找项目文件失败", working: false, steps: &found };
    let at = column(ui, area, 0.0, 560.0);
    let h = ai::task(c, ui, id("task.find"), at, first);
    let all = [(Icon::File, "读了 app/page.tsx"), (Icon::Pencil, "改了 app/layout.tsx"), (Icon::Pencil, "改了 app/page.tsx")];
    // At rest the last edit has failed; played, the steps come one by one.
    let t = clock(c, ui, "task", 3.0);
    let shown = t.map_or(3, |t| (t as usize + 1).min(3));
    let working = t.is_some_and(|t| t < 3.0);
    let steps: Vec<(Icon, &str, Status)> = all[..shown]
        .iter()
        .enumerate()
        .map(|(i, &(icon, title))| {
            let status = match t {
                None if i == 2 => Status::Error,
                Some(t) if t < 3.0 && i + 1 == shown => Status::Running,
                _ => Status::Done,
            };
            (icon, title, status)
        })
        .collect();
    let second = Task { doing: "正在更新页面元数据", did: "更新了页面元数据", failed: "更新页面元数据失败", working, steps: &steps };
    let below = column(ui, area, h + 4.0, 560.0);
    ai::task(c, ui, id("task.meta"), below, second);
}

// ---- Terminal -------------------------------------------------------------------

pub fn terminal(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    const BUILD: &str = "> next build\n  Creating an optimized build\n  Compiled successfully\n  Route /        1.2 kB\n  Route /about   0.8 kB";
    replay(c, ui, area, "term");
    let t = clock(c, ui, "term", 3.0).unwrap_or(3.0);
    let lines = BUILD.lines().count();
    let shown = ((t / 3.0 * lines as f32) as usize).min(lines);
    let output = BUILD.lines().take(shown).collect::<Vec<_>>().join("\n");
    let at = column(ui, area, 0.0, 600.0);
    let h = ai::terminal(c, ui, id("term.build"), at, "pnpm build", &output, (t >= 3.0).then_some(0));
    let lint = "app/page.tsx\n  12:7  error  'data' is defined but never used";
    let below = column(ui, area, h + 4.0, 600.0);
    ai::terminal(c, ui, id("term.lint"), below, "pnpm lint", lint, Some(1));
}

// ---- Test Results ----------------------------------------------------------------

pub fn test_results(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let cart = [Test { name: "合计包含运费", error: "" }, Test { name: "空购物车为零", error: "" }];
    let pay = [
        Test { name: "扣款成功后生成订单", error: "" },
        Test { name: "被拒的卡会重试", error: "期望调用 2 次，实际 1 次\n  at payment.test.ts:48" },
    ];
    let suites = [Suite { file: "cart.test.ts", tests: &cart }, Suite { file: "payment.test.ts", tests: &pay }];
    let at = column(ui, area, 0.0, 600.0);
    ai::test_results(c, ui, id("tests"), at, &suites);
}

// ---- Tool -----------------------------------------------------------------------

pub fn tool(c: &mut Canvas<'_>, ui: &mut Ui, area: Rect) {
    let done = Tool { what: "node -v", input: "node -v && npm -v", output: "v24.1.0\n11.3.0", state: ToolState::Done };
    let failed = Tool { what: "pnpm -v", input: "pnpm -v", output: "pnpm: command not found", state: ToolState::Failed };
    let at = column(ui, area, 0.0, 560.0);
    let mut y = ai::tool(c, ui, id("tool.node"), at, done).0;
    let at = column(ui, area, y, 560.0);
    y += ai::tool(c, ui, id("tool.pnpm"), at, failed).0;
    let answer = ui.number(id("tool.answer")) as u8;
    let t = clock(c, ui, "tool.clock", 1.5).unwrap_or(0.0);
    let state = match answer {
        1 if t < 1.5 => ToolState::Running,
        1 => ToolState::Done,
        2 => ToolState::Denied,
        _ => ToolState::Asking,
    };
    let output = if state == ToolState::Done { "已安装 pnpm 10.4.0" } else { "" };
    let install = Tool { what: "npm install -g pnpm", input: "npm install -g pnpm", output, state };
    let at = column(ui, area, y + 6.0, 560.0);
    let (h, answered) = ai::tool(c, ui, id("tool.install"), at, install);
    if let Some(yes) = answered {
        ui.set_number(id("tool.answer"), if yes { 1.0 } else { 2.0 });
        start(c, ui, "tool.clock");
    }
    // A step on its own line, for comparison.
    let line = Line { icon: Some(Icon::Search), title: "正在等你回答时，其余步骤照常显示", ..Default::default() };
    let at = column(ui, area, y + h + 14.0, 560.0);
    ai::leaf(c, ui, id("tool.note"), at, line);
}
