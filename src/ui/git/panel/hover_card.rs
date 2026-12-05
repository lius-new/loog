//! Section ids, the hovered row and the commit/tag hover cards.

use super::*;

/// The drawer row under the pointer, which shows its action buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitHover {
    Worktree(PathBuf),
    Section(u8),
    File(u8, PathBuf),
    /// A folder row of a section grouped by folder.
    Folder(u8, PathBuf),
    /// A stash, by commit id.
    Stash(String),
    /// A tag, by its full name.
    Tag(String),
    /// A history commit, by commit id.
    Commit(String),
    /// A file of an expanded history commit.
    CommitFile(String, PathBuf),
}

/// A history commit's hover card, beside its row.
#[derive(Clone, Debug, PartialEq)]
pub struct CommitCard {
    pub oid: String,
    /// The commit's row on screen when the card was requested.
    pub anchor: UiRect,
    pub details: Result<crate::features::git::CommitDetails, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagCard {
    pub repository: PathBuf,
    pub tag: TagInfo,
    pub anchor: UiRect,
    pub details: Result<crate::features::git::TagDetails, String>,
}

pub(crate) const CARD_W: f32 = 420.0;
pub(crate) const CARD_PAD: f32 = 12.0;
pub(crate) const CARD_LINE_H: f32 = 18.0;
pub(crate) const CARD_MAX_MESSAGE_LINES: usize = 16;

pub(crate) enum CardLine {
    Text(Vec<(String, lgui::prelude::Color)>, bool),
    Separator,
}

/// The hovered history commit's card, to the right of Source Control.
pub fn render_commit_card(viewport: UiRect, app: &GitPanelState) -> Option<Element> {
    let card = app.ui.commit_card.as_ref()?;
    if app.ui.hover.as_ref() != Some(&GitHover::Commit(card.oid.clone())) {
        return None;
    }
    let summary = app
        .model
        .history()
        .and_then(|history| history.commits.as_ref().ok())
        .and_then(|commits| commits.iter().find(|commit| commit.oid == card.oid));
    let width = CARD_W.min(viewport.width() - 16.0).max(160.0);
    let inner = width - CARD_PAD * 2.0;

    let mut lines = Vec::new();
    append_commit_card_lines(&mut lines, &card.details, inner);
    lines.push(CardLine::Separator);
    let mut footer = vec![(
        crate::features::git::diff_document::short_oid(&card.oid).to_owned(),
        theme::c().text_soft,
    )];
    if let Some(summary) = summary.filter(|summary| !summary.decorations.is_empty()) {
        footer.push((
            format!(
                "  {}",
                summary
                    .decorations
                    .iter()
                    .map(|value| crate::ui::git::history_badges::display_name(value))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            theme::c().text_dim,
        ));
    }
    lines.push(CardLine::Text(footer, false));

    Some(render_hover_card(viewport, card.anchor, lines))
}

pub(crate) fn append_commit_card_lines(
    lines: &mut Vec<CardLine>,
    details: &Result<crate::features::git::CommitDetails, String>,
    inner: f32,
) {
    match details {
        Ok(details) => {
            lines.push(CardLine::Text(
                vec![(details.author.clone(), theme::c().text_bright)],
                true,
            ));
            lines.push(CardLine::Text(
                vec![(
                    format!("{}  ·  {}", details.author_email, details.date),
                    theme::c().text_dim,
                )],
                false,
            ));
            lines.push(CardLine::Separator);
            let mut message = wrap_text(&details.message.replace('\t', "    "), inner);
            if message.len() > CARD_MAX_MESSAGE_LINES {
                message.truncate(CARD_MAX_MESSAGE_LINES);
                message.push("…".into());
            }
            lines.extend(
                message
                    .into_iter()
                    .map(|line| CardLine::Text(vec![(line, theme::c().text)], false)),
            );
            if details.files_changed > 0 {
                lines.push(CardLine::Separator);
                let plural = |count: usize, word: &str| {
                    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
                };
                let mut stats = vec![(
                    format!("{} changed", plural(details.files_changed, "file")),
                    theme::c().text_soft,
                )];
                if details.insertions > 0 {
                    stats.push((", ".into(), theme::c().text_soft));
                    stats.push((
                        format!("{}(+)", plural(details.insertions, "insertion")),
                        theme::c().git.added,
                    ));
                }
                if details.deletions > 0 {
                    stats.push((", ".into(), theme::c().text_soft));
                    stats.push((
                        format!("{}(-)", plural(details.deletions, "deletion")),
                        theme::c().git.deleted,
                    ));
                }
                lines.push(CardLine::Text(stats, false));
            }
        }
        Err(error) => lines.extend(
            wrap_text(error, inner)
                .into_iter()
                .map(|line| CardLine::Text(vec![(line, theme::c().error_text)], false)),
        ),
    }
}

pub(crate) fn render_hover_card(
    viewport: UiRect,
    anchor: UiRect,
    mut lines: Vec<CardLine>,
) -> Element {
    let width = CARD_W.min(viewport.width() - 16.0).max(160.0);
    let separator = CARD_SEPARATOR_H;
    let available = (viewport.height() - 16.0 - CARD_PAD * 2.0).max(0.0);
    fit_card_lines(&mut lines, available);
    let height = CARD_PAD * 2.0 + card_lines_height(&lines);
    let left = (anchor.right + 6.0)
        .min(viewport.right - width - 8.0)
        .max(viewport.left + 8.0);
    let top = anchor
        .top
        .min(viewport.bottom - height - 8.0)
        .max(viewport.top + 8.0);
    let rect = UiRect::new(left, top, left + width, top + height);
    let mut surface = theme::bordered(rect, theme::c().surface, theme::c().border, 6.0, 1.0)
        .shadow(
            lgui::prelude::ShadowStyle::new(lgui::prelude::Color::BLACK)
                .alpha(theme::c().shadow_alpha)
                .offset(0.0, 2.0)
                .blur(3.0),
        );
    let mut y = rect.top + CARD_PAD;
    for line in lines {
        match line {
            CardLine::Separator => {
                let line_y = y + (separator - 1.0) / 2.0;
                surface = surface.child(panel(
                    UiRect::new(
                        rect.left + CARD_PAD,
                        line_y,
                        rect.right - CARD_PAD,
                        line_y + 1.0,
                    ),
                    VisualStyle::filled(theme::c().border),
                ));
                y += separator;
            }
            CardLine::Text(pieces, bold) => {
                surface = card_text_line(surface, rect, y, pieces, bold);
                y += CARD_LINE_H;
            }
        }
    }
    surface
}

pub(super) const CARD_SEPARATOR_H: f32 = 11.0;

pub(super) fn card_line_height(line: &CardLine) -> f32 {
    match line {
        CardLine::Text(..) => CARD_LINE_H,
        CardLine::Separator => CARD_SEPARATOR_H,
    }
}

pub(super) fn card_lines_height(lines: &[CardLine]) -> f32 {
    lines.iter().map(card_line_height).sum()
}

/// Drops the lines that do not fit in `available` height, ending with an
/// ellipsis line when there is room for one.
pub(super) fn fit_card_lines(lines: &mut Vec<CardLine>, available: f32) {
    let mut used = 0.0;
    let keep = lines
        .iter()
        .take_while(|line| {
            used += card_line_height(line);
            used <= available
        })
        .count();
    if keep == lines.len() {
        return;
    }
    lines.truncate(keep);
    while !lines.is_empty() && card_lines_height(lines) + CARD_LINE_H > available {
        lines.pop();
    }
    if available >= CARD_LINE_H {
        lines.push(CardLine::Text(
            vec![("…".into(), theme::c().text_dim)],
            false,
        ));
    }
}

/// One line of text pieces, each ellipsized to what is left of the card.
pub(super) fn card_text_line(
    mut surface: Element,
    rect: UiRect,
    y: f32,
    pieces: Vec<(String, lgui::prelude::Color)>,
    bold: bool,
) -> Element {
    let weight = if bold { 700 } else { 400 };
    let mut x = rect.left + CARD_PAD;
    for (piece, color) in pieces {
        let piece_w = crate::ui::tabs::measure(&piece, theme::UI_SIZE, weight);
        let piece = crate::ui::tabs::ellipsize(
            &piece,
            (rect.right - CARD_PAD - x).max(0.0),
            theme::UI_SIZE,
            weight,
        );
        surface = surface.child(text(
            UiRect::new(x, y, rect.right - CARD_PAD, y + CARD_LINE_H),
            piece,
            if bold {
                theme::mono_bold(color, theme::UI_SIZE)
            } else {
                theme::mono(color, theme::UI_SIZE)
            },
        ));
        x += piece_w;
    }
    surface
}
