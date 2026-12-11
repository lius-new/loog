//! A changed file's row: its actions, buttons and press handling.

use super::*;
use crate::features::localization::tr;
use crate::ui::git::hover;

/// Buttons on a section header, left to right.
pub(crate) fn section_actions(section: u8) -> &'static [RowAction] {
    match section {
        STAGED => &[],
        UNSTAGED | UNTRACKED => &[RowAction::Discard],
        // Marking every conflict resolved at once is too easy to regret.
        _ => &[],
    }
}

/// Buttons on a file row, left to right.
pub(crate) fn file_actions(section: u8) -> &'static [RowAction] {
    match section {
        STAGED => &[RowAction::OpenFile],
        CONFLICTS => &[
            RowAction::OpenFile,
            RowAction::KeepCurrent,
            RowAction::TakeIncoming,
            RowAction::Stage,
        ],
        _ => &[RowAction::OpenFile, RowAction::Discard],
    }
}

impl RowAction {
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::OpenFile => "go-to-file",
            Self::Stage => "plus",
            Self::Unstage => "minus",
            Self::Discard => "discard",
            Self::KeepCurrent => "arrow-left",
            Self::TakeIncoming => "arrow-right",
        }
    }

    pub(crate) fn section_name(self, section: u8) -> &'static str {
        match self {
            Self::OpenFile | Self::KeepCurrent | Self::TakeIncoming => self.file_name(section),
            Self::Stage => tr("Stage All Changes"),
            Self::Unstage => tr("Unstage All Changes"),
            Self::Discard if section == UNTRACKED => tr("Delete All Untracked Files"),
            Self::Discard => tr("Discard All Changes"),
        }
    }

    pub(crate) fn file_name(self, section: u8) -> &'static str {
        match self {
            Self::OpenFile => tr("Open File"),
            Self::Stage if section == CONFLICTS => tr("Mark as Resolved"),
            Self::Stage => tr("Stage Changes"),
            Self::Unstage => tr("Unstage Changes"),
            Self::Discard if section == UNTRACKED => tr("Delete File"),
            Self::Discard => tr("Discard Changes"),
            Self::KeepCurrent => tr("Keep Current (Ours)"),
            Self::TakeIncoming => tr("Take Incoming (Theirs)"),
        }
    }

    /// Run a Git action on `paths` from `section`. Opening a file needs the
    /// editor, so rows handle it themselves.
    pub(crate) fn run(self, state: &Binding, store: &Snapshot, section: u8, paths: Vec<PathBuf>) {
        match self {
            Self::OpenFile => {}
            Self::Stage => {
                state.dispatch(Command::StagePaths { paths });
            }
            Self::Unstage => {
                state.dispatch(Command::UnstagePaths { paths });
            }
            Self::Discard if section == UNTRACKED => {
                state.dispatch(Command::RequestDiscard {
                    tracked: Vec::new(),
                    untracked: paths,
                });
            }
            Self::Discard => {
                // A mixed list holds untracked files too, which are deleted, not restored.
                let snapshot = store.get();
                let (untracked, tracked): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| {
                    snapshot
                        .active()
                        .and_then(|repository| repository.files.get(path))
                        .is_some_and(|file| file.worktree == ChangeKind::Untracked)
                });
                state.dispatch(Command::RequestDiscard { tracked, untracked });
            }
            Self::KeepCurrent | Self::TakeIncoming => {
                let side = if self == Self::KeepCurrent {
                    ConflictSide::Ours
                } else {
                    ConflictSide::Theirs
                };
                for path in paths {
                    state.dispatch(Command::ResolveConflict { path, side });
                }
            }
        }
    }
}

pub(crate) struct RowButton {
    pub(super) key: String,
    pub(super) icon: &'static str,
    pub(super) name: &'static str,
    pub(super) on_click: Box<dyn Fn() + Send + Sync>,
}

/// Add `buttons` to `row`, right-aligned to end at `right`.
pub(crate) fn row_buttons(
    mut row: Element,
    rect: UiRect,
    right: f32,
    buttons: Vec<RowButton>,
    state: &Binding,
) -> Element {
    // One read for the whole row; its buttons exist only while it is hovered.
    let hover = state.get().ui.control_hover;
    let mut left = right - BUTTON_W * buttons.len() as f32;
    for button in buttons {
        let slot = UiRect::new(left, rect.top + 1.0, left + BUTTON_W, rect.bottom - 1.0);
        let on_click = button.on_click;
        let icon_key = button.key.clone();
        let hovered = hover::is(hover.as_deref(), &button.key);
        let tracked = state.clone();
        let hover_key = button.key.clone();
        let control = Element::new(move |cx| {
            let style = if hovered {
                VisualStyle::filled(theme::c().active_line).radius(3.0)
            } else {
                VisualStyle::default()
            };
            UiElement::panel(cx.id, slot, style).children(cx.children)
        })
        .key(button.key)
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics(Semantics::new(SemanticRole::Button).name(button.name))
        .cursor(CursorIcon::Pointer)
        .on_pointer_down_with_button(move |cx, _pointer, button| {
            if button == PointerButton::Left {
                cx.stop_propagation();
            }
        })
        .on_click(move |cx: &mut UiEventContext| {
            on_click();
            cx.stop_propagation();
        })
        .child(crate::ui::drawer::drawer_icon(
            lgui::core::UiId::owned(format!("{icon_key}-icon")),
            button.icon,
            UiRect::new(
                slot.left + 3.0,
                slot.top + (slot.height() - 14.0) / 2.0,
                slot.left + 17.0,
                slot.top + (slot.height() + 14.0) / 2.0,
            ),
            theme::c().text_muted,
        ));
        row = row.child(hover::track(control, &tracked, hover_key));
        left += BUTTON_W;
    }
    row
}

/// The side of a change a file row shows: the staged or the working one, as
/// the section it sits in decides.
pub(super) fn file_side_kind(file_state: &FileState, section: u8) -> ChangeKind {
    let side_kind = if section == STAGED {
        file_state.index
    } else {
        file_state.worktree
    };
    if file_state.conflict.is_some() || section == CONFLICTS {
        ChangeKind::Unmerged
    } else if side_kind == ChangeKind::Unmodified {
        file_state.display_kind()
    } else {
        side_kind
    }
}

/// What a pointer press on a changed file's row acts on.
#[derive(Clone)]
pub(super) struct FilePress {
    pub(super) repository: PathBuf,
    pub(super) path: PathBuf,
    pub(super) target: DiffTarget,
    pub(super) section: u8,
    pub(super) order: std::sync::Arc<Vec<PathBuf>>,
    pub(super) state: Binding,
}

impl FilePress {
    pub(super) fn pressed(
        &self,
        cx: &mut UiEventContext,
        pointer: lgui::core::PointerData,
        button: PointerButton,
    ) {
        match button {
            PointerButton::Left => {
                // Like Explorer, defer opening until release so a drag can
                // land on a pane or create a split instead of opening Changes.
                let request = crate::features::git::DiffRequest {
                    repository_root: self.repository.clone(),
                    path: self.path.clone(),
                    target: self.target,
                };
                let at = cx.window_point(pointer.point);
                self.state.dispatch(Command::PressChange {
                    request,
                    untracked: self.section == UNTRACKED,
                    point: (at.x, at.y),
                    section: self.section,
                    order: self.order.clone(),
                });
            }
            PointerButton::Right => {
                let at = cx.window_point(pointer.point);
                self.open_menu((at.x, at.y));
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn open_menu(&self, pos: (f32, f32)) {
        let target = GitMenuTarget::File {
            repository: self.repository.clone(),
            path: self.path.clone(),
            section: self.section,
        };
        let selection_key = (self.section, self.path.clone());
        self.state.update(move |app| {
            // Right-clicking outside the selection starts over.
            if !app.ui.selection.contains(&selection_key) {
                app.ui.selection.clear();
                app.ui.selection_anchor = None;
            }
            app.ui.menu = Some(GitMenu {
                pos,
                target,
                hover: None,
            });
        });
    }
}

/// The hover actions of a file row, right-aligned over its indicator.
pub(super) fn file_action_buttons(
    actions: &[RowAction],
    row_key: &str,
    press: &FilePress,
    store: &Snapshot,
    editor_focus: &UiFocusHandle,
) -> Vec<RowButton> {
    let section = press.section;
    actions
        .iter()
        .map(|&action| {
            let action_state = press.state.clone();
            let action_store = store.clone();
            let action_path = press.path.clone();
            let open_path = press.repository.join(&press.path);
            let open_focus = editor_focus.clone();
            RowButton {
                key: format!("{row_key}-{action:?}"),
                icon: action.icon(),
                name: action.file_name(section),
                on_click: Box::new(move || {
                    if action == RowAction::OpenFile {
                        if action_state.dispatch(Command::OpenFile {
                            path: open_path.clone(),
                        }) {
                            open_focus.focus();
                        }
                    } else {
                        action.run(
                            &action_state,
                            &action_store,
                            section,
                            vec![action_path.clone()],
                        );
                    }
                }),
            }
        })
        .collect()
}

/// The box that only chooses what the next commit takes; nothing is staged here.
pub(super) fn commit_choice_box(
    rect: UiRect,
    row_key: &str,
    path: &Path,
    section: u8,
    check: CheckState,
    state: &Binding,
) -> Element {
    let choose_state = state.clone();
    let choose_path = path.to_path_buf();
    let untracked = section == UNTRACKED;
    crate::ui::git::drawer::check_box(
        UiRect::new(rect.right - 26.0, rect.top, rect.right - 6.0, rect.bottom),
        format!("{row_key}-staged"),
        format!(
            "{} {}",
            if check == CheckState::Checked {
                tr("Leave out of commit")
            } else {
                tr("Include in commit")
            },
            path.display()
        ),
        check,
        section != CONFLICTS,
        move || {
            let path = choose_path.clone();
            choose_state.update(move |app| app.ui.commit_selection.toggle_file(path, untracked));
        },
    )
}

/// A changed-file row: the file, where it sits and how it is marked.
pub(crate) struct FileSpec {
    pub path: PathBuf,
    // Folders above it in a grouped section: indented, by file name.
    pub depth: usize,
    pub file_state: FileState,
    pub section: u8,
    pub target: DiffTarget,
    pub active: bool,
    pub hovered: bool,
    // Picked with Ctrl/Shift-click, together with `order`: the section's
    // visible files in row order, for Shift range selection.
    pub selected: bool,
    pub check: CheckState,
    pub order: std::sync::Arc<Vec<PathBuf>>,
    pub repository_root: PathBuf,
}

pub(crate) fn file_row(
    rect: UiRect,
    file: FileSpec,
    state: Binding,
    store: Snapshot,
    editor_focus: UiFocusHandle,
) -> Element {
    let FileSpec {
        path,
        depth,
        file_state,
        section,
        target,
        active,
        hovered,
        selected,
        check,
        order,
        repository_root,
    } = file;
    let side_kind = file_side_kind(&file_state, section);
    let actions = file_actions(section)
        .iter()
        .copied()
        .filter(|action| {
            section == CONFLICTS || !matches!(action, RowAction::Stage | RowAction::Unstage)
        })
        .collect::<Vec<_>>();
    // Reserve room for action buttons only while the row is hovered.
    let trailing_w = if hovered {
        BUTTON_W * actions.len() as f32 + 34.0
    } else {
        44.0
    };
    let indent = depth as f32 * TREE_INDENT;
    let name_left = rect.left + 32.0 + indent;
    let name_viewport = UiRect::new(name_left, rect.top, rect.right - trailing_w, rect.bottom);
    let row_key = format!("git-file-{target:?}-{}", path.display());
    let press = FilePress {
        repository: repository_root,
        path: path.clone(),
        target,
        section,
        order,
        state: state.clone(),
    };
    let pressed = press.clone();
    let mut row = Element::new(move |cx| {
        let style = if active || selected {
            VisualStyle::filled(theme::c().active_line)
        } else if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        };
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .key(row_key.clone())
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .on_pointer_down_with_button(move |cx, pointer, button| pressed.pressed(cx, pointer, button))
    .child(crate::ui::drawer::drawer_icon(
        UiId::owned(format!("{row_key}-file-icon")),
        crate::ui::file_icons::icon_for_file(
            &path.file_name().unwrap_or_default().to_string_lossy(),
        ),
        UiRect::new(
            rect.left + 10.0 + indent,
            rect.top + (rect.height() - 16.0) / 2.0,
            rect.left + 26.0 + indent,
            rect.top + (rect.height() + 16.0) / 2.0,
        ),
        theme::c().text_muted,
    ))
    .child(change_path_label(
        name_viewport,
        &path,
        // Grouped rows sit under their folder row already.
        depth == 0,
        side_kind,
    ))
    .child(commit_choice_box(
        rect, &row_key, &path, section, check, &state,
    ));
    if active {
        row = row.child(panel(
            UiRect::new(rect.left, rect.top, rect.left + 2.0, rect.bottom),
            VisualStyle::filled(theme::c().accent),
        ));
    }
    if !hovered {
        return row.child(text(
            UiRect::new(rect.right - 40.0, rect.top, rect.right - 26.0, rect.bottom),
            side_kind.indicator(),
            theme::mono(change_color(side_kind), 10.0).centered(),
        ));
    }
    let buttons = file_action_buttons(&actions, &row_key, &press, &store, &editor_focus);
    row_buttons(row, rect, rect.right - 30.0, buttons, &state)
}

/// Which section's folder actions suit files of these kinds: unstaging when all
/// are staged, discarding untracked files when all are untracked, else the
/// unstaged actions.
pub(super) fn folder_actions_section(kinds: impl Iterator<Item = u8>) -> u8 {
    let kinds = kinds.collect::<Vec<_>>();
    let all = |kind: u8| kinds.iter().all(|&k| k == kind);
    if all(STAGED) {
        STAGED
    } else if all(UNTRACKED) {
        UNTRACKED
    } else {
        UNSTAGED
    }
}
