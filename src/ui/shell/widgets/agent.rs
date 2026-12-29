//! Conversations, what an agent did in one, and the effects of the library.

use super::components::{Done, icon};
use loog_extension_host::components::{
    Activity, AskKind, Component, Ends, FileNode, Status, ToolState, Turn,
};
use loog_render::{Canvas, Rect};
use loog_ui::agent as ai;
use loog_ui::chat::{self, Ask, Question};
use loog_ui::core::{part, Id, Ui};
use loog_ui::display;
use loog_ui::effects::{self, ScrollFade, Shimmer};
use loog_ui::kit::label;
use loog_ui::rich;
use loog_ui::surfaces::Menu;
use loog_ui::thread::{self, Act, Piece, Prompt, PromptAct, TreeEntry};
use serde_json::json;

const TEXT: f32 = 13.0;
const LINE: f32 = 22.0;

/// The names the model and effort menus of `id` keep their choice under.
pub(super) fn groups(id: Id) -> [String; 2] {
    [format!("component model {id:?}"), format!("component effort {id:?}")]
}

pub(super) fn size(component: &Component, drawn: Option<f32>) -> (f32, f32) {
    use Component as C;
    let height = |estimate: f32| (420.0, drawn.unwrap_or(estimate));
    match component {
        C::MessageScroller { .. } => (420.0, 220.0),
        C::Chat { .. } => (420.0, 300.0),
        C::Questionnaire { .. } => (420.0, 260.0),
        C::Context { .. } => (60.0, 32.0),
        C::ModelSelector { .. } => (300.0, 32.0),
        C::ScrollFade { .. } | C::FadeBox { .. } => (420.0, 120.0),
        C::Shimmer { .. } => (420.0, LINE),
        C::Direction { .. } => (360.0, 64.0),
        C::Checkpoint { .. } | C::Task { .. } | C::Reasoning { .. } => height(32.0),
        C::Suggestion { .. } => height(38.0),
        C::PromptInput { files, .. } => height(if files.is_empty() { 80.0 } else { 116.0 }),
        C::FileTree { entries, .. } => height(26.0 * entries.len() as f32),
        _ => height(120.0),
    }
}

fn status(status: Status) -> ai::Status {
    match status {
        Status::Done => ai::Status::Done,
        Status::Running => ai::Status::Running,
        Status::Error => ai::Status::Error,
        Status::Waiting => ai::Status::Waiting,
    }
}

/// The steps that have a mark of their own, as the library takes them.
fn marked(steps: &[Activity]) -> Vec<(loog_ui::icons::Icon, &str, ai::Status)> {
    steps
        .iter()
        .map(|step| (step.icon.map_or(loog_ui::icons::Icon::File, icon), step.title.as_str(), status(step.status)))
        .collect()
}

/// Calls `done` with the library's tree for `nodes`.
fn with_tree(nodes: &[FileNode], done: &mut dyn FnMut(&[TreeEntry<'_>])) {
    // A folder borrows what is inside it, so each is built while the entries
    // below it are still in scope.
    fn next<'a>(left: &'a [FileNode], mut built: Vec<TreeEntry<'a>>, done: &mut dyn FnMut(&[TreeEntry<'_>])) {
        let Some((first, rest)) = left.split_first() else {
            return done(&built);
        };
        match &first.children {
            None => {
                built.push(TreeEntry { name: &first.name, inside: None });
                next(rest, built, done);
            }
            Some(children) => with_tree(children, &mut |inside| {
                let mut built: Vec<TreeEntry<'_>> = built.clone();
                built.push(TreeEntry { name: &first.name, inside: Some(inside) });
                next(rest, built, done);
            }),
        }
    }
    next(nodes, Vec::new(), done);
}

/// Radio items for `names`, keeping the choice under `group`.
fn radios<'a>(names: &'a [String], group: &'a str) -> Vec<Menu<'a>> {
    names.iter().enumerate().map(|(at, name)| Menu::Radio(name, group, at)).collect()
}

/// The turns of a conversation, the person's as bubbles and the replies as
/// Markdown. Returns how tall they are, where the last question starts and
/// which of the person's was asked to be edited.
fn turns(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    (x, y, w): (f32, f32, f32),
    all: &[Turn],
) -> (f32, f32, Option<usize>) {
    let (mut used, mut last, mut edit) = (0.0_f32, 0.0, None);
    for (at, turn) in all.iter().enumerate() {
        let item = part(id, 100 + at);
        if turn.mine {
            last = (used - 40.0).max(0.0);
            let (height, act) = thread::user_turn(canvas, ui, item, Rect::new(x, y + used, w, 0.0), &turn.text);
            used += height;
            if act == Some(Act::Edit) {
                edit = Some(at);
            }
        } else {
            used += rich::markdown(canvas, ui, item, x, y + used, w, &turn.text) + 12.0;
        }
    }
    (used, last, edit)
}

/// Draws `component` in `r`. Returns what was done with it, and the height it
/// used when that follows its words.
pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    component: &Component,
) -> (Option<Done>, Option<f32>) {
    use Component as C;
    let mut done = None;
    let mut used = None;
    let press = |value: serde_json::Value| Some(("press", value.to_string()));
    match component {
        C::MessageScroller { messages } => {
            let messages: Vec<(i32, bool, String)> = messages
                .iter()
                .enumerate()
                .map(|(at, turn)| (at as i32, turn.mine, turn.text.clone()))
                .collect();
            chat::message_scroller(canvas, ui, id, r, &messages);
        }
        C::Chat { turns: all } => {
            let mut edit = None;
            thread::thread(canvas, ui, id, r, |ui, canvas, x, y, w| {
                let (height, last, asked) = turns(canvas, ui, id, (x, y, w), all);
                edit = asked;
                (height, last)
            });
            done = edit.and_then(|at| press(json!(at)));
        }
        C::AiMessage { prompt, reply } => {
            let (mut height, act) = thread::user_turn(canvas, ui, id, r, prompt);
            if act == Some(Act::Edit) {
                done = Some(("edit", "null".to_owned()));
            }
            height += rich::markdown(canvas, ui, part(id, 1), r.x, r.y + height + 4.0, r.w, reply) + 8.0;
            let actions = part(id, 2);
            let row = Rect::new(r.x, r.y + height, r.w, 28.0);
            let (under, act) = thread::reply_actions(canvas, ui, actions, row, reply);
            if act == Some(Act::Retry) {
                done = Some(("retry", "null".to_owned()));
            }
            for (at, rating) in [(11, "good"), (12, "bad")] {
                if ui.fired(part(actions, at)) {
                    done = Some(("rate", json!(rating).to_string()));
                }
            }
            used = Some(height + under);
        }
        C::Questionnaire { questions } => {
            let options: Vec<Vec<&str>> =
                questions.iter().map(|q| q.options.iter().map(String::as_str).collect()).collect();
            let asked: Vec<Question<'_>> = questions
                .iter()
                .zip(&options)
                .map(|(q, options)| Question {
                    title: &q.title,
                    ask: match q.kind {
                        AskKind::One => Ask::One(options),
                        AskKind::Many => Ask::Many(options),
                        AskKind::Text => Ask::Text,
                    },
                    optional: q.optional,
                })
                .collect();
            // Told once when it is sent, not each frame it stays so.
            let told = part(id, 900);
            let sent = chat::questionnaire(canvas, ui, id, r, &asked);
            if sent && !ui.flag(told) {
                let answers: Vec<String> =
                    asked.iter().enumerate().map(|(at, q)| chat::answer(ui, id, at, q)).collect();
                done = Some(("submit", json!(answers).to_string()));
            }
            ui.set_flag(told, sent);
        }
        C::ChainOfThought { title, steps } => {
            let sources: Vec<Vec<&str>> =
                steps.iter().map(|step| step.sources.iter().map(String::as_str).collect()).collect();
            let thoughts: Vec<ai::Thought<'_>> = steps
                .iter()
                .zip(&sources)
                .map(|(step, sources)| ai::Thought {
                    title: &step.title,
                    detail: &step.detail,
                    status: status(step.status),
                    sources,
                    ..Default::default()
                })
                .collect();
            used = Some(ai::chain_of_thought(canvas, ui, id, r, title, &thoughts));
        }
        C::Checkpoint { text } => {
            let (height, restore) = thread::checkpoint(canvas, ui, id, r, text);
            done = restore.then(|| ("press", "null".to_owned()));
            used = Some(height);
        }
        C::Confirmation { title, detail } => {
            let (height, answer) = ai::confirmation(canvas, ui, id, r, title, detail);
            done = answer.and_then(|yes| press(json!(yes)));
            used = Some(height);
        }
        C::Context { input, output, limit } => {
            let x = if ui.rtl { r.x + r.w } else { r.x };
            thread::context_meter(canvas, ui, id, x, r.y, *input, *output, *limit);
        }
        C::FileTree { entries, .. } => with_tree(entries, &mut |entries| {
            used = Some(thread::file_tree(canvas, ui, id, r, entries));
        }),
        C::InlineCitation { pieces } => {
            let pieces: Vec<Piece<'_>> = pieces
                .iter()
                .map(|p| match p.url.is_empty() {
                    true => Piece::Words(&p.text),
                    false => Piece::Source { title: &p.title, url: &p.url, quote: &p.quote },
                })
                .collect();
            used = Some(thread::cited(canvas, ui, id, r, &pieces));
        }
        C::ModelSelector { models, efforts, .. } => {
            let [model, effort] = groups(id);
            let x = if ui.rtl { r.x + r.w } else { r.x };
            thread::model_selector(canvas, ui, id, x, r.y, &radios(models, &model), &radios(efforts, &effort));
        }
        C::PromptInput { placeholder, files, busy, models, efforts, .. } => {
            let [model, effort] = groups(id);
            let (models, efforts) = (radios(models, &model), radios(efforts, &effort));
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            let prompt = Prompt { placeholder, files: &files, busy: *busy, models: &models, efforts: &efforts };
            let (height, act) = thread::prompt_input(canvas, ui, id, r, prompt);
            done = act.map(|act| match act {
                PromptAct::Send(text) => ("send", json!(text).to_string()),
                PromptAct::Stop => ("stop", "null".to_owned()),
                PromptAct::Attach => ("attach", "null".to_owned()),
                PromptAct::Remove(at) => ("remove", at.to_string()),
            });
            used = Some(height);
        }
        C::Plan { description, steps } => {
            let steps: Vec<(&str, ai::Status)> =
                steps.iter().map(|step| (step.title.as_str(), status(step.status))).collect();
            used = Some(ai::plan(canvas, ui, id, r, description, &steps));
        }
        C::Queue { items } => {
            let todos: Vec<ai::Todo<'_>> = items
                .iter()
                .map(|step| ai::Todo { title: &step.title, detail: &step.detail, status: status(step.status) })
                .collect();
            used = Some(ai::queue(canvas, ui, id, r, &todos));
        }
        C::Reasoning { text, running, seconds } => {
            used = Some(ai::reasoning(canvas, ui, id, r, text, *running, *seconds));
        }
        C::Sources { links } => {
            let links: Vec<(&str, &str)> =
                links.iter().map(|link| (link.title.as_str(), link.url.as_str())).collect();
            used = Some(ai::sources(canvas, ui, id, r, &links));
        }
        C::StackTrace { summary, error, frames } => {
            let frames: Vec<ai::Frame<'_>> = frames
                .iter()
                .map(|f| ai::Frame { call: &f.call, place: &f.place, library: f.library })
                .collect();
            let (height, pressed) = ai::stack_trace(canvas, ui, id, r, summary, error, &frames);
            done = pressed.and_then(|at| press(json!(at)));
            used = Some(height);
        }
        C::Subagent { title, task, model, tools, seconds, calls, result, running } => {
            let tools: Vec<&str> = tools.iter().map(String::as_str).collect();
            let calls = marked(calls);
            let shown = ai::Subagent {
                name: title,
                task,
                model,
                tools: &tools,
                seconds: *seconds,
                calls: &calls,
                result,
                running: *running,
            };
            used = Some(ai::subagent(canvas, ui, id, r, shown));
        }
        C::Suggestion { prompts } => {
            let prompts: Vec<&str> = prompts.iter().map(String::as_str).collect();
            let (height, picked) = thread::suggestions(canvas, ui, id, r, &prompts);
            done = picked.and_then(|at| press(json!(prompts[at])));
            used = Some(height);
        }
        C::Task { doing, did, failed, working, steps } => {
            let steps = marked(steps);
            let shown = ai::Task { doing, did, failed, working: *working, steps: &steps };
            used = Some(ai::task(canvas, ui, id, r, shown));
        }
        C::Terminal { command, output, exit } => {
            used = Some(ai::terminal(canvas, ui, id, r, command, output, *exit));
        }
        C::TestResults { suites } => {
            let tests: Vec<Vec<ai::Test<'_>>> = suites
                .iter()
                .map(|s| s.tests.iter().map(|t| ai::Test { name: &t.name, error: &t.error }).collect())
                .collect();
            let suites: Vec<ai::Suite<'_>> =
                suites.iter().zip(&tests).map(|(s, tests)| ai::Suite { file: &s.file, tests }).collect();
            used = Some(ai::test_results(canvas, ui, id, r, &suites));
        }
        C::Tool { title, input, output, state } => {
            let state = match state {
                ToolState::Asking => ai::ToolState::Asking,
                ToolState::Running => ai::ToolState::Running,
                ToolState::Done => ai::ToolState::Done,
                ToolState::Failed => ai::ToolState::Failed,
                ToolState::Denied => ai::ToolState::Denied,
            };
            let shown = ai::Tool { what: title, input, output, state };
            let (height, answer) = ai::tool(canvas, ui, id, r, shown);
            done = answer.and_then(|yes| press(json!(yes)));
            used = Some(height);
        }
        C::Shimmer { text } => {
            let ink = ui.theme.muted_foreground;
            effects::label(canvas, ui, id, r, TEXT, ink, text, Shimmer::default());
        }
        C::ScrollFade { lines, ends } => {
            let fade = match ends {
                Ends::Both => ScrollFade::BOTH,
                Ends::Start => ScrollFade::START,
                Ends::End => ScrollFade::END,
                Ends::None => ScrollFade::NONE,
            };
            let length = lines.len() as f32 * LINE;
            display::scroll_area_faded(canvas, ui, id, r, "Lines", length, false, fade, |canvas, ui, x, y| {
                for (at, line) in lines.iter().enumerate() {
                    let row = Rect::new(x + 8.0, y + at as f32 * LINE, r.w - 16.0, LINE);
                    label(canvas, ui, row, TEXT, ui.theme.foreground, line);
                }
            });
        }
        C::FadeBox { lines, still } => {
            let width = lines.iter().map(|line| canvas.text_width(TEXT, line)).fold(0.0, f32::max);
            let how = display::FadeBox::new(width, lines.len() as f32 * LINE);
            let how = if *still { how.still() } else { how };
            display::fade_box(canvas, ui, id, r, how, |canvas, ui, at| {
                for (i, line) in lines.iter().enumerate() {
                    canvas.text(at.x, at.y + i as f32 * LINE + 3.0, TEXT, ui.theme.foreground, line);
                }
            });
        }
        C::Direction { rtl, text, value } => {
            // Only for the sample: the rest of the window keeps its own.
            let before = std::mem::replace(&mut ui.rtl, *rtl);
            label(canvas, ui, Rect::new(r.x, r.y, r.w, LINE), TEXT, ui.theme.foreground, text);
            display::progress(canvas, ui, id, Rect::new(r.x, r.y + LINE, r.w, 36.0), "Progress", *value);
            ui.rtl = before;
        }
        _ => {}
    }
    (done, used)
}
