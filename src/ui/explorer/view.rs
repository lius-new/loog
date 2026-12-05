//! File drawer: an empty-state prompt when no folder is open, or the folders'
//! file tree when one is. Also owns the right-click capture and resize handle.
//!
//! The tree is lazy: opening a folder reads only its top level, and a
//! sub-directory is read from disk only when first expanded. Renders read from
//! the cached listings, so no filesystem I/O happens per frame. The opened
//! folders themselves are shown as root nodes (expanded by default) with their
//! contents indented beneath it.
//!
//! The view reads only the Explorer projection and its frame inputs; anything
//! touching other features goes out as a [`Command`].

use std::path::Path;

use lgui::core::{
    CursorIcon, EventPolicy, IconStyle, Point, PointerButton, UiElement, UiEventKind,
    UiEventPayload, UiId, WheelUnit, clip, precompiled,
};
use lgui::prelude::{Color, Element, TextAlign, UiRect, VisualStyle, panel, text};

use super::commands::{Command, Commands, Decoration, EditInput, Frame, GitTone};
use super::source::{self, Entry};
use super::state::{ExplorerPanelState, ExplorerReveal, RowHover};
use crate::features::explorer::ExplorerCreateKind;
use crate::ui::components::input::{self, AccessInputOptions, InputBinding, InputStyle};
use crate::ui::components::state_access::StateAccess;
use crate::ui::components::{divider, scrollbar};
use crate::ui::drawer::drawer_icon;
use crate::ui::theme;

mod build;
use self::build::*;
mod editing;
use self::editing::*;
mod empty;
use self::empty::*;
mod index;
use self::index::*;
mod rows;
use self::rows::*;
mod tooltips;
use self::tooltips::*;
/// What a root's width was remembered for: its key and tree revision, and the width.
type Remembered = std::collections::HashMap<(String, u32, u32), (u64, f32)>;

const ROW_H: f32 = theme::DRAWER_ROW_H;
const CREATE_ROW_H: f32 = 28.0;
const INDENT: f32 = 12.0;
const TREE_ICON_SIZE: f32 = 16.0;
const TREE_ICON_GAP: f32 = 4.0;
const TREE_LABEL_OFFSET: f32 = TREE_ICON_SIZE + TREE_ICON_GAP;
/// Extra shaping room so the final glyph is not wrapped or clipped prematurely.
const TREE_TEXT_PAD: f32 = 6.0;
const DIRECTORY_RIGHT_PAD: f32 = 12.0;
const STATUS_RIGHT_PAD: f32 = 8.0;
const STATUS_WIDTH: f32 = 17.0;
const STATUS_GAP: f32 = 5.0;
const FILE_RIGHT_PAD: f32 = STATUS_RIGHT_PAD + STATUS_WIDTH + STATUS_GAP;
/// A root's badge chip: the space before it, its side padding and its widest size.
const BADGE_GAP: f32 = 4.0;
const BADGE_PAD_X: f32 = 6.0;
const BADGE_MAX_W: f32 = 120.0;

type Access = StateAccess<ExplorerPanelState>;

impl TreeContext<'_> {
    fn row_visible(&self, y: f32, height: f32) -> bool {
        y + height > self.visible.0 && y < self.visible.1
    }
}

/// Rows built beyond each viewport edge so short scrolls need no rebuild.
const OVERSCAN: f32 = ROW_H * 8.0;

/// Right-click capture over empty space; rows above it win hit-testing.
fn background_capture(
    content_rect: UiRect,
    commands: &Commands,
    clear_hover: super::state::RowHover,
) -> Element {
    let menu_commands = commands.clone();
    panel(content_rect, VisualStyle::default())
        .event_policy(EventPolicy::INTERACTIVE)
        .on_event_capture(UiEventKind::PointerMove, move |_cx, _payload| {
            clear_hover.set(None);
        })
        .on_pointer_down_with_button(move |_cx, p, button| {
            if button == PointerButton::Right {
                menu_commands.dispatch(Command::OpenMenu {
                    point: (p.point.x, p.point.y),
                    target: None,
                });
            }
        })
}

/// The drawer's left-edge resize handle: an 8px hit strip over a 1px divider.
fn resize_handle(rect: UiRect, commands: &Commands, resizing: bool) -> Element {
    let handle_rect = UiRect::new(rect.left, rect.top, rect.left + 8.0, rect.bottom);
    let win_right = rect.right;
    let down = commands.clone();
    let drag = commands.clone();
    let up = commands.clone();
    let handle = crate::ui::components::resize_handle::render(
        "file-tree-resize-handle",
        handle_rect,
        UiRect::new(rect.left, rect.top, rect.left + 1.0, rect.bottom),
        CursorIcon::ResizeHorizontal,
        resizing,
    )
    .on_pointer_down_with_button(move |_cx, _p, button| {
        if button == PointerButton::Left {
            down.dispatch(Command::ResizeStart);
        }
    })
    .on_pointer_drag(move |_cx, p| {
        drag.dispatch(Command::Resize(resized_sidebar_width(win_right, p.point.x)));
    })
    .on_pointer_up(move |_cx, _p| up.dispatch(Command::ResizeEnd));
    handle
}

/// Directories pinned at the top while their rows scroll beneath, with the
/// guides of their ancestors drawn again over them.
fn sticky_headers(
    mut bar: Element,
    tree: &TreeContext<'_>,
    rows: &TreeIndex,
    scroll: f32,
) -> Element {
    let TreeContext {
        panel: s,
        frame,
        rect: content_rect,
        scroll: (scroll_x, _),
        active_guide,
        ..
    } = *tree;
    let stickies = sticky_rows(rows, content_rect.top, scroll);
    // The pinned rows above each pinned row that are its ancestors: their
    // guides run beside it.
    let mut ancestors: Vec<Vec<usize>> = Vec::with_capacity(stickies.len());
    let mut stack: Vec<usize> = Vec::new();
    for (index, sticky) in stickies.iter().enumerate() {
        while stack
            .last()
            .is_some_and(|&above| stickies[above].directory.depth >= sticky.directory.depth)
        {
            stack.pop();
        }
        ancestors.push(stack.clone());
        stack.push(index);
    }
    for (index, sticky) in stickies.iter().enumerate().rev() {
        let directory = &sticky.directory;
        let indent = content_rect.left + INDENT + directory.depth as f32 * INDENT;
        // The workspace root keeps its plain color, as in the tree itself.
        let label_color = if directory.depth == 0 {
            theme::c().text_soft
        } else {
            tree_label_color(directory.entry.decoration(frame), theme::c().text_soft)
        };
        bar = bar.child(dir_row(
            tree,
            &directory.entry,
            RowPlace {
                indent,
                y: sticky.top,
                content_offset_x: -scroll_x,
            },
            directory.is_expanded,
            true,
            false,
            label_color,
        ));
        // The pinned row hides the guides of the directories above it, so
        // they are drawn again over it. The rows of those directories come
        // after this one and stay on top of any guide they overlap.
        for &above in &ancestors[index] {
            let above = &stickies[above].directory;
            let active = above.entry.guide_active(active_guide);
            if !(active || s.ui.hovered) {
                continue;
            }
            let indent = content_rect.left + INDENT + above.depth as f32 * INDENT;
            let x = indent + TREE_ICON_SIZE / 2.0 - scroll_x;
            bar = bar.child(divider::vertical_pixel(
                Point::new(x, sticky.top),
                sticky.top + ROW_H,
                content_rect,
                divider::VerticalPlacement::Overlay(0.0, 0.0),
                guide_color(active),
            ));
        }
    }

    bar
}

/// What one pass over the tree reads.
struct Pass<'a> {
    s: &'a ExplorerPanelState,
    state: &'a Access,
    frame: &'a Frame<'a>,
    commands: &'a Commands,
    input: &'a EditInput,
    content_rect: UiRect,
    tips: &'a std::cell::RefCell<Vec<PathTip>>,
}

/// Rows near the viewport, pinned directories, wheel scrolling and the scrollbar.
fn populate_tree(mut bar: Element, pass: &Pass<'_>) -> Element {
    let Pass {
        s,
        state,
        frame,
        commands,
        input,
        content_rect,
        tips,
    } = *pass;
    let roots = source::roots(s);
    let content_right = roots
        .iter()
        .map(|entry| tree_content_right(entry, s, content_rect.left))
        .fold(content_rect.right, f32::max);
    let max_scroll_x = (content_right - content_rect.right).max(0.0);
    let scroll_x = s.ui.scroll_x.clamp(0.0, max_scroll_x);

    // Only rows near the viewport get UI nodes. The scroll offset is clamped
    // by the content height, which is known only after a pass, so a pass
    // built for a stale offset is redone once for the clamped one.
    let active_guide = source::active_guide(s, frame);
    let build = |scroll_hint: f32| {
        tips.borrow_mut().clear();
        let tree = TreeContext {
            panel: s,
            state: state,
            frame,
            commands: commands,
            input: input,
            rect: content_rect,
            scroll: (scroll_x, scroll_hint),
            content_right,
            tips,
            active_guide,
            visible: (
                content_rect.top + scroll_hint - OVERSCAN,
                content_rect.bottom + scroll_hint + OVERSCAN,
            ),
        };
        build_roots(&tree, &roots)
    };
    let (mut tree_els, mut rows, mut content_bottom) = build(s.ui.scroll);
    let max_scroll = (content_bottom - content_rect.bottom).max(0.0);
    let mut scroll = s.ui.scroll.clamp(0.0, max_scroll);
    if let Some(target) = s.ui.reveal {
        scroll = revealed_scroll(scroll, target, content_rect.height(), max_scroll);
    }
    if scroll != s.ui.scroll {
        (tree_els, rows, content_bottom) = build(scroll);
    }
    let tree = TreeContext {
        panel: s,
        state: state,
        frame,
        commands: commands,
        input: input,
        rect: content_rect,
        scroll: (scroll_x, scroll),
        content_right,
        tips,
        active_guide,
        visible: (0.0, 0.0),
    };

    let st = state.clone();
    bar = bar.on_event(UiEventKind::Wheel, move |_cx, payload| {
        if let UiEventPayload::Wheel { delta } = payload {
            let (step_x, step_y) = match delta.unit {
                WheelUnit::Lines => (delta.x * ROW_H * 3.0, delta.y * ROW_H * 3.0),
                WheelUnit::Pixels => (delta.x, delta.y),
            };
            st.update(move |panel| {
                // Start from the scroll on screen, which a reveal may have moved.
                panel.ui.reveal = None;
                panel.ui.scroll = (scroll - step_y).clamp(0.0, max_scroll);
                panel.ui.scroll_x = (panel.ui.scroll_x - step_x).clamp(0.0, max_scroll_x);
            });
        }
    });

    let mut clip_el = clip(content_rect, -scroll_x, -scroll);
    for el in tree_els {
        clip_el = clip_el.child(el);
    }
    bar = bar.child(clip_el);

    bar = sticky_headers(bar, &tree, &rows, scroll);

    if max_scroll > 0.0 && (s.ui.hovered || s.ui.scrollbar_dragging) {
        bar = bar.child(vertical_scrollbar(
            content_rect,
            content_bottom,
            scroll,
            state.clone(),
        ));
    }
    bar
}

pub fn render(
    rect: UiRect,
    state: Access,
    frame: &Frame<'_>,
    commands: Commands,
    input: EditInput,
    tree_focus: lgui::core::UiFocusHandle,
) -> Element {
    let s = state.get();
    let tips = std::cell::RefCell::new(Vec::new());
    // The tree starts at the top of the drawer; Search and Outline sit below it.
    let content_rect = rect;

    let mut bar = Element::new(move |cx| {
        UiElement::panel(
            UiId::new("explorer-tree"),
            rect,
            VisualStyle::filled(theme::c().sidebar),
        )
        .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE);

    // Background right-click capture: covers the drawer at the lowest z-order.
    // Rows and the resize handle are drawn later and sit above it, so they win
    // hit-testing and this only receives events on empty space.
    let capture = background_capture(content_rect, &commands, frame.hover.clone());
    bar = bar.child(capture);

    // Content: empty-state prompt, or all root folders in the current project.
    if s.model.roots().is_empty()
        && s.resources.roots.is_empty()
        && s.resources.bookmarks.is_empty()
    {
        for el in empty_state(content_rect, &commands) {
            bar = bar.child(el);
        }
    } else {
        bar = populate_tree(
            bar,
            &Pass {
                s: &s,
                state: &state,
                frame,
                commands: &commands,
                input: &input,
                content_rect,
                tips: &tips,
            },
        );
    }

    // Resize handle on the drawer's left edge. An 8px invisible hit strip
    // (drawn last, above the file rows) carries the drag; the 1px filled panel
    // inside it is the visible divider.
    if frame.resizable {
        bar = bar.child(resize_handle(rect, &commands, frame.resizing));
    }

    let bar = bar.child(path_tooltips(
        tips.into_inner(),
        s.ui.menu.is_none() && s.ui.resource_menu.is_none() && !frame.resizing,
    ));
    super::navigation::attach(
        bar,
        content_rect,
        state,
        commands,
        tree_focus,
        frame.active_resource.cloned(),
    )
}

fn resized_sidebar_width(window_right: f32, pointer_x: f32) -> f32 {
    (window_right - pointer_x).clamp(theme::SIDEBAR_MIN_W, theme::SIDEBAR_MAX_W)
}

/// Fixed vertical scrollbar for the file tree. Only the draggable thumb is
/// painted; the track remains invisible like the scrollbars in modern editors.
fn vertical_scrollbar(rect: UiRect, content_bottom: f32, scroll: f32, state: Access) -> Element {
    let content_top = rect.top + 8.0;
    let content_h = (content_bottom - content_top).max(1.0);
    let viewport_h = rect.height();
    let max_scroll = (content_bottom - rect.bottom).max(0.0);

    let track = UiRect::new(
        rect.right - scrollbar::SIZE,
        rect.top + 8.0,
        rect.right,
        rect.bottom - 8.0,
    );
    let thumb_h = (track.height() * viewport_h / content_h)
        .max(scrollbar::MIN_THUMB_LENGTH)
        .min(track.height());
    let travel = track.height() - thumb_h;
    let thumb_top = if max_scroll == 0.0 {
        track.top
    } else {
        track.top + travel * (scroll / max_scroll)
    };

    // Draggable thumb: on pointer-down we remember how far above the thumb's
    // top the cursor is, then map the pointer's vertical movement through the
    // track's travel range onto the scroll range. Track geometry and the
    // scroll range are fixed during a drag (content height can't change), so
    // capturing them here is safe.
    let track_top = track.top;
    let st_down = state.clone();
    let st_move = state.clone();
    let st_up = state;
    scrollbar::thumb(UiRect::new(
        track.left + scrollbar::INSET,
        thumb_top,
        track.right - scrollbar::INSET,
        thumb_top + thumb_h,
    ))
    .key("file-tree-vertical-scrollbar-thumb")
    .event_policy(EventPolicy::INTERACTIVE)
    .on_pointer_down(move |_cx, p| {
        st_down.update(move |panel| {
            panel.ui.reveal = None;
            panel.ui.scrollbar_dragging = true;
            panel.ui.scrollbar_drag_offset = p.point.y - thumb_top;
        });
    })
    .on_pointer_drag(move |_cx, p| {
        st_move.update(move |panel| {
            if panel.ui.scrollbar_dragging && travel > 0.0 {
                let t =
                    (p.point.y - track_top - panel.ui.scrollbar_drag_offset) / travel * max_scroll;
                panel.ui.scroll = t.clamp(0.0, max_scroll);
            }
        });
    })
    .on_pointer_up(move |_cx, _p| {
        st_up.update(move |panel| panel.ui.scrollbar_dragging = false);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::explorer::DirEntry;

    fn target(row: usize, covered: usize) -> ExplorerReveal {
        ExplorerReveal { row, covered }
    }

    #[test]
    fn path_hints_open_to_the_left_below_or_above_the_row() {
        let viewport = UiRect::new(0.0, 0.0, 800.0, 600.0);
        let below = path_tip_rect(
            UiRect::new(500.0, 200.0, 800.0, 220.0),
            viewport,
            320.0,
            28.0,
            false,
        );
        assert_eq!(below, UiRect::new(180.0, 224.0, 500.0, 252.0));
        let above = path_tip_rect(
            UiRect::new(500.0, 560.0, 800.0, 580.0),
            viewport,
            320.0,
            28.0,
            false,
        );
        assert_eq!(above, UiRect::new(180.0, 528.0, 500.0, 556.0));
        let narrow = path_tip_rect(
            UiRect::new(30.0, 200.0, 300.0, 220.0),
            viewport,
            600.0,
            48.0,
            false,
        );
        assert_eq!(narrow.left, 8.0);
        assert!(narrow.right < viewport.right);
    }

    #[test]
    fn path_hints_flip_to_the_right_when_the_left_side_cannot_hold_them() {
        let viewport = UiRect::new(0.0, 0.0, 800.0, 600.0);
        // An explorer at the left window edge leaves no room on its left.
        let anchor = UiRect::new(60.0, 200.0, 200.0, 220.0);
        assert!(path_tip_opens_right(anchor, viewport, 300.0));
        let rect = path_tip_rect(anchor, viewport, 300.0, 28.0, true);
        assert_eq!(rect, UiRect::new(60.0, 224.0, 360.0, 252.0));
        // Enough room on the left keeps the original side.
        assert!(!path_tip_opens_right(
            UiRect::new(500.0, 200.0, 800.0, 220.0),
            viewport,
            320.0
        ));
        // When neither side fits, the roomier side wins.
        assert!(!path_tip_opens_right(
            UiRect::new(500.0, 200.0, 700.0, 220.0),
            viewport,
            600.0
        ));
    }

    #[test]
    fn a_short_badge_is_kept_whole_and_a_long_one_is_cut_to_the_widest_chip() {
        let (short, width) = badge_fit("web-01");
        assert_eq!(short, "web-01");
        assert!(width < BADGE_MAX_W);
        let (long, width) = badge_fit("hkg20-20260326100823aada56-and-more-and-more");
        assert!(long.ends_with('…') && long.chars().count() < 40);
        assert_eq!(width, BADGE_MAX_W);
    }

    #[test]
    fn only_a_root_with_a_badge_gets_one_and_it_widens_the_content() {
        use loog_workspace_api::{Capability, EnvironmentKey, PresentedRoot, ResourceRef};
        let mut panel = ExplorerPanelState::default();
        let resource = ResourceRef::provided(
            EnvironmentKey::new("fixture", "tree").unwrap(),
            "opaque:root",
        )
        .unwrap();
        // A root keeps the descriptor it was presented with, so each case has its own scope.
        let root = |scope: u64, badge: Option<&str>| PresentedRoot {
            scope,
            resource: resource.clone(),
            name: "app".into(),
            capabilities: vec![Capability::FilesRead],
            badge: badge.map(str::to_owned),
        };
        panel.resources.sync(vec![root(7, Some("web-01"))]);
        let with = source::roots(&panel);
        assert_eq!(with[0].badge.as_deref(), Some("web-01"));
        panel.resources.sync(vec![root(8, None)]);
        let without = source::roots(&panel);
        assert_eq!(without[0].badge, None);
        let width = |entries: &[Entry]| tree_content_right(&entries[0], &panel, 0.0);
        assert!(width(&with) > width(&without));
    }

    #[test]
    fn revealed_row_in_sight_leaves_the_scroll_alone() {
        // 200px show ten rows; at scroll 100 those are rows 5 to 14.
        assert_eq!(revealed_scroll(100.0, target(8, 2), 200.0, 1000.0), 100.0);
    }

    #[test]
    fn revealed_row_under_pinned_directories_counts_as_hidden() {
        // Row 5 sits at 100px, below two pinned rows covering 100..140, so the
        // row is centred rather than left under them.
        assert_eq!(revealed_scroll(100.0, target(5, 2), 200.0, 1000.0), 10.0);
    }

    #[test]
    fn revealed_row_out_of_sight_is_centred_and_clamped() {
        assert_eq!(revealed_scroll(0.0, target(40, 1), 200.0, 2000.0), 710.0);
        assert_eq!(revealed_scroll(500.0, target(1, 1), 200.0, 2000.0), 0.0);
        assert_eq!(revealed_scroll(0.0, target(40, 1), 200.0, 650.0), 650.0);
    }

    fn directory(key: &str, depth: usize, source_y: f32) -> StickyDirectory {
        StickyDirectory {
            key: key.to_string(),
            name: key.to_string(),
            depth,
            source_y,
            is_expanded: true,
            entry: Entry::local(key.into(), key.into(), true),
        }
    }

    type TestRow = (f32, usize, Vec<StickyDirectory>);

    fn row(y: f32, depth: usize, path: &[StickyDirectory]) -> TestRow {
        (y, depth, path.to_vec())
    }

    /// Builds an index from rows given with their full directory ancestry,
    /// sharing a directory between rows by its key.
    fn index_of(rows: Vec<TestRow>) -> TreeIndex {
        let mut index = TreeIndex::default();
        for (y, depth, path) in rows {
            let mut parent = None;
            for directory in &path {
                let existing = index
                    .dirs
                    .iter()
                    .position(|dir| dir.directory.key == directory.key);
                parent = Some(match existing {
                    Some(position) => position as u32,
                    None => index.push_dir(directory.clone(), parent),
                });
            }
            index.rows.push(TreeRowMeta {
                y,
                depth,
                dir: parent.unwrap(),
            });
        }
        index
    }

    #[test]
    fn pins_the_current_directory_and_its_ancestors() {
        let root = directory("root", 0, 8.0);
        let src = directory("src", 1, 28.0);
        let rows = index_of(vec![
            row(8.0, 0, std::slice::from_ref(&root)),
            row(28.0, 1, &[root.clone(), src.clone()]),
            row(48.0, 2, &[root.clone(), src.clone()]),
            row(68.0, 2, &[root.clone(), src.clone()]),
        ]);

        let sticky = sticky_rows(&rows, 0.0, 48.0);

        assert_eq!(sticky.len(), 2);
        assert_eq!(sticky[0].directory.key, "root");
        assert_eq!(sticky[0].top, 0.0);
        assert_eq!(sticky[1].directory.key, "src");
        assert_eq!(sticky[1].top, ROW_H);
    }

    #[test]
    fn next_sibling_pushes_the_current_directory_out() {
        let root = directory("root", 0, 8.0);
        let src = directory("src", 1, 28.0);
        let tests = directory("tests", 1, 88.0);
        let rows = index_of(vec![
            row(8.0, 0, std::slice::from_ref(&root)),
            row(28.0, 1, &[root.clone(), src.clone()]),
            row(48.0, 2, &[root.clone(), src.clone()]),
            row(68.0, 2, &[root.clone(), src.clone()]),
            row(88.0, 1, &[root.clone(), tests.clone()]),
        ]);

        let being_pushed = sticky_rows(&rows, 0.0, 55.0);
        assert_eq!(being_pushed[1].directory.key, "src");
        assert_eq!(being_pushed[1].top, 13.0);

        let replaced = sticky_rows(&rows, 0.0, 68.0);
        assert_eq!(replaced[1].directory.key, "tests");
        assert_eq!(replaced[1].top, ROW_H);
    }

    #[test]
    fn waits_until_a_directory_reaches_its_sticky_slot() {
        let root = directory("root", 0, 8.0);
        let rows = index_of(vec![row(8.0, 0, std::slice::from_ref(&root))]);

        assert!(sticky_rows(&rows, 0.0, 7.0).is_empty());
        assert_eq!(sticky_rows(&rows, 0.0, 8.0).len(), 1);
    }

    #[test]
    fn project_roots_stack_above_the_current_projects_directory_path() {
        let first = directory("first", 0, 8.0);
        let src = directory("first/src", 1, 28.0);
        let second = directory("second", 0, 88.0);
        let lib = directory("second/lib", 1, 108.0);
        let third = directory("third", 0, 168.0);
        let rows = index_of(vec![
            row(8.0, 0, std::slice::from_ref(&first)),
            row(28.0, 1, &[first.clone(), src.clone()]),
            row(48.0, 2, &[first.clone(), src.clone()]),
            row(68.0, 2, &[first.clone(), src.clone()]),
            row(88.0, 0, std::slice::from_ref(&second)),
            row(108.0, 1, &[second.clone(), lib.clone()]),
            row(128.0, 2, &[second.clone(), lib.clone()]),
            row(148.0, 2, &[second.clone(), lib.clone()]),
            row(168.0, 0, std::slice::from_ref(&third)),
        ]);
        let signature = |scroll| {
            sticky_rows(&rows, 0.0, scroll)
                .into_iter()
                .map(|sticky| (sticky.directory.key, sticky.top))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            signature(88.0),
            vec![
                ("first".into(), 0.0),
                ("second".into(), 20.0),
                ("second/lib".into(), 40.0)
            ]
        );
        assert_eq!(
            signature(128.0),
            vec![
                ("first".into(), 0.0),
                ("second".into(), 20.0),
                ("third".into(), 40.0)
            ]
        );
        assert_eq!(
            signature(20.0),
            vec![("first".into(), 0.0), ("first/src".into(), 20.0)]
        );
    }

    #[test]
    fn horizontal_range_uses_only_visible_tree_rows() {
        let root_key = "root";
        let nested = Path::new("root").join("src").to_string_lossy().into_owned();
        let nested_key = nested.as_str();
        let long_name = "a_very_long_nested_file_name.rs";
        let mut state = ExplorerPanelState::default();
        state.model.set_expanded(root_key, true);
        state.model.set_expanded(nested_key, true);
        state.model.insert_listing(
            root_key.to_string(),
            [DirEntry::new(
                &std::sync::Arc::from(Path::new(root_key)),
                "src".to_string(),
                true,
            )]
            .into_iter()
            .collect::<crate::features::explorer::Listing>()
            .into(),
        );
        state.model.insert_listing(
            nested_key.to_string(),
            [DirEntry::new(
                &std::sync::Arc::from(Path::new(nested_key)),
                long_name.to_string(),
                false,
            )]
            .into_iter()
            .collect::<crate::features::explorer::Listing>()
            .into(),
        );

        assert_eq!(
            tree_content_right(
                &Entry::local(root_key.into(), "root".into(), true),
                &state,
                100.0
            ),
            row_content_right(100.0, 2, long_name, false)
        );

        state.model.set_expanded(nested_key, false);
        assert_eq!(
            tree_content_right(
                &Entry::local(root_key.into(), "root".into(), true),
                &state,
                100.0
            ),
            row_content_right(100.0, 1, "src", true)
        );
    }

    #[test]
    fn sidebar_resize_tracks_both_drag_directions_and_clamps() {
        assert_eq!(resized_sidebar_width(1_000.0, 750.0), 250.0);
        assert_eq!(resized_sidebar_width(1_000.0, 900.0), theme::SIDEBAR_MIN_W);
        assert_eq!(resized_sidebar_width(1_000.0, 500.0), theme::SIDEBAR_MAX_W);
    }
}

#[cfg(test)]
mod width_tests {
    use super::*;
    use crate::features::explorer::Listing;
    use std::sync::Arc;

    fn listing(parent: &str, entries: &[(&str, bool)]) -> Arc<Listing> {
        Arc::new(Listing::ordered(
            Arc::from(parent),
            entries.iter().map(|(name, dir)| (*name, *dir)),
        ))
    }

    #[test]
    fn the_fast_width_matches_walking_every_row() {
        let root = std::path::PathBuf::from("proj");
        let key = |parts: &[&str]| {
            parts
                .iter()
                .fold(root.clone(), |path, part| path.join(part))
                .to_string_lossy()
                .into_owned()
        };
        let mut panel = ExplorerPanelState::default();
        let model = &mut panel.model;
        model.insert_listing(
            key(&[]),
            listing(
                &key(&[]),
                &[
                    ("src", true),
                    ("a-rather-long-file-name.rs", false),
                    ("z", false),
                ],
            ),
        );
        model.insert_listing(
            key(&["src"]),
            listing(
                &key(&["src"]),
                &[("nested-directory-with-a-long-name", true), ("b.rs", false)],
            ),
        );
        model.insert_listing(
            key(&["src", "nested-directory-with-a-long-name"]),
            listing(
                &key(&["src", "nested-directory-with-a-long-name"]),
                &[(
                    "deep-file-with-an-even-longer-name-than-the-rest.txt",
                    false,
                )],
            ),
        );
        model.insert_listing(
            key(&["unopened"]),
            listing(&key(&["unopened"]), &[("never-counted.txt", false)]),
        );
        for path in [
            key(&[]),
            key(&["src"]),
            key(&["src", "nested-directory-with-a-long-name"]),
        ] {
            model.set_expanded(&path, true);
        }
        let entry = Entry::local(root.clone(), "proj".to_owned(), true);

        let mut walked = 0.0f32;
        extend_content_right(
            &entry,
            0,
            &panel,
            12.0,
            &mut walked,
            &mut std::collections::HashSet::new(),
        );
        let fast = local_content_right(&entry, &panel, 12.0);
        assert!((fast - walked).abs() < 0.01, "fast {fast} walked {walked}");
        assert!(fast > 12.0);
        // The widest name is the deepest one, so collapsing its directory narrows the result.
        panel
            .model
            .set_expanded(&key(&["src", "nested-directory-with-a-long-name"]), false);
        let narrower = local_content_right(&entry, &panel, 12.0);
        assert!(narrower < fast);
    }
}
