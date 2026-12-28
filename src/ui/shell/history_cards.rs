//! What shows when the pointer rests on a commit or a tag of the history.

use loog_render::Rect;
use loog_ui::overlay::Side;
use loog_ui::surfaces::hover_panel;


use super::history_detail::wrap;
use super::*;
use crate::features::git::{CommitDetails, TagDetails};
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::git;

const WIDTH: f32 = 420.0;
const PAD: f32 = 12.0;
const LINE_H: f32 = 18.0;
const GAP_H: f32 = 8.0;
const MESSAGE_LINES: usize = 16;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum CardKey {
    Commit(String),
    Tag(String),
}

#[derive(Clone)]
pub(crate) enum Card {
    Commit(Result<CommitDetails, String>),
    Tag(Result<TagDetails, String>),
}

/// A line of one or more colors; none is the space between two parts.
type Line = Vec<(String, Color)>;

fn commit_lines(canvas: &mut Canvas<'_>, details: &CommitDetails, inner: f32, lines: &mut Vec<Line>) {
    lines.push(vec![(details.author.clone(), c().text_bright)]);
    lines.push(vec![(format!("{}  ·  {}", details.author_email, details.date), c().text_dim)]);
    lines.push(Vec::new());
    let mut message = wrap(canvas, &details.message.replace('\t', "    "), inner);
    if message.len() > MESSAGE_LINES {
        message.truncate(MESSAGE_LINES);
        message.push("…".into());
    }
    lines.extend(message.into_iter().map(|line| vec![(line, c().text)]));
    if details.files_changed > 0 {
        lines.push(Vec::new());
        let many = if details.files_changed == 1 { "{count} file changed" } else { "{count} files changed" };
        let mut stats = vec![(tr_with(many, &[("count", &details.files_changed.to_string())]), c().text_soft)];
        if details.insertions > 0 {
            stats.push((format!("  +{}", details.insertions), c().diff.add_mark));
        }
        if details.deletions > 0 {
            stats.push((format!("  −{}", details.deletions), c().diff.del_mark));
        }
        lines.push(stats);
    }
}

impl Shell {
    /// Reads what a card says, once, when the pointer first rests on its row.
    fn read_card(&mut self, key: CardKey) {
        if !self.history.cards.contains_key(&key) {
            let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
            self.history.cards.insert(key.clone(), None);
            let (inbox, waker) = (self.history.card_inbox.clone(), self.waker.clone());
            std::thread::spawn(move || {
                let service = git::service();
                let card = match &key {
                    CardKey::Commit(oid) => Card::Commit(
                        service
                            .and_then(|service| service.backend().commit_details(&root, oid))
                            .map_err(|error| error.user_message()),
                    ),
                    CardKey::Tag(name) => Card::Tag(
                        service
                            .and_then(|service| service.backend().tag_details(&root, name))
                            .map_err(|error| error.user_message()),
                    ),
                };
                inbox.lock().unwrap().push((key, card));
                if let Some(waker) = waker {
                    waker.wake();
                }
            });
        }
    }

    /// The card of the row `target`, shown at `anchor` once it has been read.
    /// `foot` ends a commit's card.
    pub(super) fn history_card(&mut self, canvas: &mut Canvas<'_>, target: u64, anchor: Rect, side: Side, key: CardKey, foot: &str) {
        if self.popup.is_some() || self.dialog.is_some() {
            return;
        }
        if self.controls.ui.resting(target).is_some() {
            self.read_card(key.clone());
        }
        for (key, card) in std::mem::take(&mut *self.history.card_inbox.lock().unwrap()) {
            self.history.cards.insert(key, Some(card));
        }
        let Some(Some(card)) = self.history.cards.get(&key) else { return };
        let width = WIDTH.min(self.window.0 - 16.0).max(160.0);
        let inner = width - PAD * 2.0;
        let mut lines: Vec<Line> = Vec::new();
        let failed = |canvas: &mut Canvas<'_>, error: &str, lines: &mut Vec<Line>| {
            lines.extend(wrap(canvas, error, inner).into_iter().map(|line| vec![(line, c().error)]));
        };
        match card {
            Card::Commit(Err(error)) | Card::Tag(Err(error)) => failed(canvas, error, &mut lines),
            Card::Commit(Ok(details)) => {
                commit_lines(canvas, details, inner, &mut lines);
                lines.push(Vec::new());
                lines.push(vec![(foot.to_owned(), c().text_dim)]);
            }
            Card::Tag(Ok(details)) => {
                if let CardKey::Tag(name) = &key {
                    lines.extend(wrap(canvas, name, inner).into_iter().map(|line| vec![(line, c().accent)]));
                }
                let annotated = details.annotation.is_some();
                let what = if annotated { tr("Annotated tag") } else { tr("Lightweight tag") };
                lines.push(vec![(what.to_owned(), c().text_dim)]);
                if let Some(note) = &details.annotation {
                    lines.push(Vec::new());
                    lines.push(vec![(note.tagger.clone(), c().text_bright)]);
                    lines.push(vec![(format!("{}  ·  {}", note.email, note.date), c().text_dim)]);
                    let message = wrap(canvas, &note.message.replace('\t', "    "), inner);
                    lines.extend(message.iter().take(6).map(|line| vec![(line.clone(), c().text)]));
                    if message.len() > 6 {
                        lines.push(vec![("…".into(), c().text_dim)]);
                    }
                }
                lines.push(Vec::new());
                let short: String = details.target.chars().take(7).collect();
                lines.push(vec![(format!("{}  {short}", details.target_kind), c().text_soft)]);
                if let Some(commit) = &details.commit {
                    lines.push(Vec::new());
                    commit_lines(canvas, commit, inner, &mut lines);
                }
            }
        }
        let height = |line: &Line| if line.is_empty() { GAP_H } else { LINE_H };
        let tall = (PAD * 2.0 + lines.iter().map(height).sum::<f32>()).min(self.window.1 - 16.0);
        let spoken = lines.first().and_then(|line| line.first()).map_or_else(String::new, |part| part.0.clone());
        hover_panel(canvas, &mut self.controls.ui, target, anchor, side, (width, tall), &spoken, move |ui, canvas, area| {
            let mut y = area.y + PAD;
            for line in &lines {
                if line.is_empty() {
                    canvas.fill(Rect::new(area.x + PAD, y + GAP_H * 0.5, inner, 1.0), ui.theme.border);
                    y += GAP_H;
                    continue;
                }
                if y + LINE_H > area.y + area.h {
                    break;
                }
                let mut x = area.x + PAD;
                for (words, color) in line {
                    canvas.text_fit(x, y + 2.0, (area.x + area.w - PAD - x).max(0.0), 12.0, *color, words);
                    x += canvas.text_width(12.0, words);
                }
                y += LINE_H;
            }
        });
    }
}

