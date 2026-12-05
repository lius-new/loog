//! Building the visible tree and measuring its content width.
use super::*;

/// Collects every root and its descendants into one scrollable list, returning
/// the visible-window elements, the metadata of all rows and the content
/// bottom. Each root starts a fresh ancestry; sticky roots stack while nested
/// directories follow the currently visible project's path.
pub(super) fn build_roots(
    tree: &TreeContext<'_>,
    roots: &[Entry],
) -> (Vec<Element>, TreeIndex, f32) {
    let mut y = tree.rect.top;
    let mut index = TreeIndex::default();
    let mut tree_els = Vec::new();
    for entry in roots {
        build_tree(
            tree,
            entry,
            0,
            None,
            Walk {
                y: &mut y,
                index: &mut index,
                elements: &mut tree_els,
                visited: &mut std::collections::HashSet::new(),
            },
        );
    }
    (tree_els, index, y)
}

/// Records a row's directory and position for the pinned headers, up to the
/// viewport end, and returns the directory its children belong to.
pub(super) fn register_row(
    tree: &TreeContext<'_>,
    index: &mut TreeIndex,
    entry: &Entry,
    (y, depth, expanded): (f32, usize, bool),
    parent: Option<u32>,
) -> Option<u32> {
    let mut parent = parent;
    if y < tree.visible.1 {
        if entry.directory {
            parent = Some(index.push_dir(
                StickyDirectory {
                    key: entry.key.clone(),
                    name: entry.name.clone(),
                    depth,
                    source_y: y,
                    is_expanded: expanded,
                    entry: entry.clone(),
                },
                parent,
            ));
        }
        if let Some(dir) = parent {
            index.rows.push(TreeRowMeta { y: y, depth, dir });
        }
    }
    parent
}

/// One layout and interaction path for every data source. Only visible rows
/// allocate UI elements; sticky metadata is retained up to the viewport end.
/// What the walk over the tree fills in: the running row top, the index, the elements and the keys already seen.
pub(super) struct Walk<'a> {
    pub y: &'a mut f32,
    pub index: &'a mut TreeIndex,
    pub elements: &'a mut Vec<Element>,
    pub visited: &'a mut std::collections::HashSet<String>,
}

pub(super) fn build_tree(
    tree: &TreeContext<'_>,
    entry: &Entry,
    depth: usize,
    parent: Option<u32>,
    walk: Walk<'_>,
) {
    let Walk {
        y,
        index,
        elements,
        visited,
    } = walk;
    if !visited.insert(entry.key.clone()) {
        return;
    }
    let indent = tree.rect.left + INDENT + depth as f32 * INDENT;
    let expanded = entry.expanded(tree.panel);
    let parent = register_row(tree, index, entry, (*y, depth, expanded), parent);
    if entry.renaming(tree.panel) {
        elements.push(rename_row(tree, *y, indent, entry, expanded));
    } else if tree.row_visible(*y, ROW_H) {
        if entry.directory {
            elements.push(dir_row(
                tree,
                entry,
                RowPlace {
                    indent,
                    y: *y,
                    content_offset_x: 0.0,
                },
                expanded,
                false,
                tree.frame.hover.get().as_deref() == Some(entry.key.as_str()),
                tree_label_color(entry.decoration(tree.frame), theme::c().text_soft),
            ));
        } else {
            elements.push(file_row(tree, entry, indent, *y));
        }
    }
    *y += ROW_H;
    if let Some(kind) = entry.creating(tree.panel) {
        elements.push(create_row(tree, *y, indent, kind));
        *y += CREATE_ROW_H;
    }
    if entry.directory && expanded {
        let children_top = *y;
        match entry
            .local_path()
            .filter(|_| source::can_skip_rows(tree.panel))
        {
            Some(path) => {
                // Only the rows near the viewport become entries. A sibling whose whole subtree
                // lies above or below it just advances the layout cursor by its row count.
                if let Some(listing) = tree.panel.model.listing(&entry.key) {
                    for child in listing.iter() {
                        let rows = 1 + if child.is_dir {
                            tree.panel.model.child_rows_below(&entry.key, child.name)
                        } else {
                            0
                        };
                        let height = rows as f32 * ROW_H;
                        if *y + height <= tree.visible.0 || *y >= tree.visible.1 {
                            *y += height;
                            continue;
                        }
                        let child = Entry::local(
                            path.join(child.name),
                            child.name.to_owned(),
                            child.is_dir,
                        );
                        build_tree(
                            tree,
                            &child,
                            depth + 1,
                            parent,
                            Walk {
                                y: &mut *y,
                                index: &mut *index,
                                elements: &mut *elements,
                                visited: &mut *visited,
                            },
                        );
                    }
                }
            }
            None => {
                for child in entry.children(tree.panel, depth) {
                    build_tree(
                        tree,
                        &child,
                        depth + 1,
                        parent,
                        Walk {
                            y: &mut *y,
                            index: &mut *index,
                            elements: &mut *elements,
                            visited: &mut *visited,
                        },
                    );
                }
            }
        }
        // Like VS Code: every guide shows while the pointer is over the drawer,
        // and only the active row's guide when it is not. Two neighbouring tones
        // tell them apart: the brighter one for the active row's guide. The cheap
        // visibility checks come first, since this runs for every row of the pass.
        if *y > children_top && tree.row_visible(children_top, *y - children_top) {
            let active = entry.guide_active(tree.active_guide);
            if active || tree.panel.ui.hovered {
                let guide_x = indent + TREE_ICON_SIZE / 2.0;
                elements.push(divider::vertical_pixel(
                    Point::new(guide_x, children_top),
                    *y,
                    tree.rect,
                    divider::VerticalPlacement::Scrolled(tree.scroll.0, tree.scroll.1),
                    guide_color(active),
                ));
            }
        }
    }
}

/// Right edge required by expanded tree rows. Reuse the tab strip's cached
/// shaped widths so CJK and fallback glyphs contribute their actual advances.
pub(super) fn tree_content_right(entry: &Entry, s: &ExplorerPanelState, left: f32) -> f32 {
    // Measuring every expanded row is slow in a large tree, and the answer only changes when a
    // listing or an expansion does, so a local root's width is remembered per tree revision.
    thread_local! {
        static REMEMBERED: std::cell::RefCell<Remembered> = Default::default();
    }
    let remembered = entry
        .local_path()
        .map(|_| {
            // The width of one letter stands in for the current font.
            let font = crate::ui::tabs::measure("W", theme::UI_SIZE, 400).to_bits();
            (entry.key.clone(), left.to_bits(), font)
        })
        .filter(|_| source::can_skip_rows(s));
    let revision = s.model.revision();
    if let Some(key) = &remembered
        && let Some(width) = REMEMBERED.with(|cache| {
            cache
                .borrow()
                .get(key)
                .filter(|(cached, _)| *cached == revision)
                .map(|(_, width)| *width)
        })
    {
        return width;
    }
    let mut right = left;
    if entry.local_path().is_some() && entry.badge.is_none() {
        right = local_content_right(entry, s, left);
    } else {
        extend_content_right(
            entry,
            0,
            s,
            left,
            &mut right,
            &mut std::collections::HashSet::new(),
        );
    }
    if let Some(key) = remembered {
        REMEMBERED.with(|cache| cache.borrow_mut().insert(key, (revision, right)));
    }
    right
}

/// The same answer as [extend_content_right] for a local root, without visiting every row: the
/// cache remembers the widest directory name and widest file name of each listing, so only the
/// expanded directories are walked and each name is measured once, when its listing is loaded.
pub(super) fn local_content_right(entry: &Entry, s: &ExplorerPanelState, left: f32) -> f32 {
    let mut right = row_content_right(left, 0, &entry.name, entry.directory);
    // One letter's width stands in for the current font.
    let epoch = crate::ui::tabs::measure("W", theme::UI_SIZE, 400).to_bits();
    if entry.directory && s.model.is_expanded(&entry.key) {
        widen_to_listing(s, &entry.key, 0, left, epoch, &mut right);
    }
    right
}

pub(super) fn widen_to_listing(
    s: &ExplorerPanelState,
    key: &str,
    depth: usize,
    left: f32,
    epoch: u32,
    right: &mut f32,
) {
    let widths = s.model.name_widths(key, epoch, |listing| {
        let (mut widest_dir, mut widest_file) = (0.0f32, 0.0f32);
        for entry in listing.iter() {
            let width =
                crate::ui::tabs::measure_once(entry.name, theme::UI_SIZE, 400) + TREE_TEXT_PAD;
            if entry.is_dir {
                widest_dir = widest_dir.max(width);
            } else {
                widest_file = widest_file.max(width);
            }
        }
        (widest_dir, widest_file)
    });
    let Some((widest_dir, widest_file)) = widths else {
        return;
    };
    // The listing's rows sit one level below the directory.
    let base = left + INDENT + (depth + 1) as f32 * INDENT + TREE_LABEL_OFFSET;
    if widest_dir > 0.0 {
        *right = right.max(base + widest_dir + DIRECTORY_RIGHT_PAD);
    }
    if widest_file > 0.0 {
        *right = right.max(base + widest_file + FILE_RIGHT_PAD);
    }
    for child in s.model.expanded_children(key) {
        widen_to_listing(s, &child, depth + 1, left, epoch, right);
    }
}

/// Width measurement uses the same source adapter and expanded nodes as layout.
pub(super) fn extend_content_right(
    entry: &Entry,
    depth: usize,
    s: &ExplorerPanelState,
    left: f32,
    right: &mut f32,
    visited: &mut std::collections::HashSet<String>,
) {
    if !visited.insert(entry.key.clone()) {
        return;
    }
    let mut row_right = row_content_right(left, depth, &entry.name, entry.directory);
    if let Some(badge) = entry.badge.as_deref() {
        row_right += BADGE_GAP + badge_fit(badge).1;
    }
    *right = right.max(row_right);
    if entry.directory && entry.expanded(s) {
        for child in entry.children(s, depth) {
            extend_content_right(&child, depth + 1, s, left, right, visited);
        }
    }
}

pub(super) fn row_content_right(left: f32, depth: usize, name: &str, is_dir: bool) -> f32 {
    let right_pad = if is_dir {
        DIRECTORY_RIGHT_PAD
    } else {
        FILE_RIGHT_PAD
    };
    left + INDENT + depth as f32 * INDENT + TREE_LABEL_OFFSET + tree_label_width(name) + right_pad
}

/// Keep scrolled project roots in stacked slots, followed by the current
/// project's directory ancestry. Sibling directories still replace one another.
pub(super) fn sticky_rows(index: &TreeIndex, viewport_top: f32, scroll: f32) -> Vec<StickyRow> {
    if scroll <= 0.0 {
        return Vec::new();
    }

    let mut pinned = Vec::new();
    let mut active: Option<u32> = None;
    for row in &index.rows {
        if row.depth == 0 {
            let slot_top = viewport_top + pinned.len() as f32 * ROW_H;
            if row.y - scroll > slot_top {
                break;
            }
            pinned.push(StickyRow {
                directory: index.dirs[row.dir as usize].directory.clone(),
                top: slot_top,
            });
            active = Some(row.dir);
            continue;
        }
        let slot_top = viewport_top + (pinned.len().saturating_sub(1) + row.depth) as f32 * ROW_H;
        if row.y - scroll <= slot_top {
            active = Some(row.dir);
        }
    }

    let previous_roots = pinned.len().saturating_sub(1);
    let chain = active.map(|dir| index.chain(dir)).unwrap_or_default();
    pinned.extend(chain.into_iter().skip(1).map(|dir| {
        let directory = index.dirs[dir as usize].directory.clone();
        let slot_top = viewport_top + (previous_roots + directory.depth) as f32 * ROW_H;
        let boundary_top = index
            .rows
            .iter()
            .find(|row| row.y > directory.source_y && !index.within(dir, row.dir))
            .map(|row| row.y - scroll - ROW_H)
            .unwrap_or(slot_top);
        StickyRow {
            directory,
            top: slot_top.min(boundary_top),
        }
    }));
    pinned
}

/// Scroll offset that shows the revealed row. A row already in sight, below
/// the directory rows pinned above it, leaves the tree where it is; otherwise
/// the row is centred.
pub(super) fn revealed_scroll(
    scroll: f32,
    target: ExplorerReveal,
    viewport_h: f32,
    max_scroll: f32,
) -> f32 {
    let top = target.row as f32 * ROW_H;
    let covered = target.covered as f32 * ROW_H;
    if top - covered >= scroll && top + ROW_H <= scroll + viewport_h {
        return scroll;
    }
    (top - (viewport_h - ROW_H) / 2.0).clamp(0.0, max_scroll)
}
