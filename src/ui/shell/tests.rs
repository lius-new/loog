use super::*;
use loog_render::platform::win32::{GpuPreference, Offscreen};
use loog_editor_core::text::Selection;
use loog_render::{Key, Modifiers};

const WIDTH: u32 = 1100;
const HEIGHT: u32 = 640;

fn shell() -> Shell {
    Shell::new(&FontSettings::EDITOR).unwrap()
}

thread_local!(
    /// The clock of the frames drawn so far.
    static TIME: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) }
);

#[track_caller]
fn frame(view: &mut Offscreen, shell: &mut Shell) {
    // A second frame a moment later, by which whatever moves has arrived.
    let at = TIME.get();
    TIME.set(at + 2.0);
    view.frame(shell, at).unwrap();
    view.frame(shell, at + 1.0).unwrap();
    assert_eq!(view.verify().unwrap(), 0, "a partial redraw differs from a full one");
}

/// Writes the frame as a bitmap when `LOOG_UI_SHOT` names a folder.
fn shot(view: &Offscreen, name: &str) {
    let Some(folder) = std::env::var_os("LOOG_UI_SHOT") else { return };
    let pixels = view.pixels().unwrap();
    let mut bitmap = Vec::from(*b"BM");
    bitmap.extend((54 + pixels.len() as u32).to_le_bytes());
    bitmap.extend([0; 4]);
    for value in [54u32, 40, WIDTH, (-(HEIGHT as i32)) as u32] {
        bitmap.extend(value.to_le_bytes());
    }
    bitmap.extend([1, 0, 32, 0]);
    bitmap.extend([0; 24]);
    bitmap.extend(pixels);
    std::fs::write(Path::new(&folder).join(format!("{name}.bmp")), bitmap).unwrap();
}

fn chord(shell: &mut Shell, key: Key, ctrl: bool, shift: bool) {
    shell.event(Event::Key { key, mods: Modifiers { ctrl, shift, ..Modifiers::default() } });
}

fn click(shell: &mut Shell, target: Hit) {
    let r = shell.hits.rect_of(&target).unwrap_or_else(|| panic!("{target:?} is not shown"));
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    shell.event(Event::press(x, y));
    shell.event(Event::release(x, y));
}

/// A folder with a few files, removed again when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let root = std::env::temp_dir().join(format!("loog-shell-{}-{name}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/main.rs"),
            "//! 示例 😀\nfn main() {\n    let answer = 42;\n    println!(\"{answer}\");\n}\n",
        )
        .unwrap();
        std::fs::write(root.join("notes.txt"), "one\ntwo\n").unwrap();
        Folder(root)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_folder_is_browsed_edited_split_and_saved() {
    let folder = Folder::new("browse");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shot(&view, "welcome");

    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    assert_eq!(shell.explorer.rows.len(), 2);
    click(&mut shell, Hit::Tree(0));
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Tree(1));
    frame(&mut view, &mut shell);
    assert!(shell.workspace.active_path().unwrap().ends_with("main.rs"));

    // Typing keeps the preview tab, and save writes it out.
    let pane = shell.workspace.active_pane();
    click(&mut shell, Hit::Code(pane));
    for c in "// x\n".chars() {
        if c == '\n' {
            chord(&mut shell, Key::Enter, false, false);
        } else {
            shell.event(Event::Text(c));
        }
    }
    frame(&mut view, &mut shell);
    let tab = shell.workspace.active().unwrap();
    assert!(shell.workspace.is_view_dirty(tab));
    chord(&mut shell, Key::Char('S'), true, false);
    assert!(!shell.workspace.is_view_dirty(tab));

    chord(&mut shell, Key::Char('\\'), true, false);
    frame(&mut view, &mut shell);
    assert_eq!(shell.workspace.pane_count(), 2);
    shot(&view, "split");
}

#[test]
fn a_highlight_fades_in() {
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    view.frame(&mut shell, 0.0).unwrap();
    let r = shell.hits.rect_of(&Hit::Welcome(3)).unwrap();
    shell.event(Event::PointerMove { x: r.x + 4.0, y: r.y + 4.0 });
    let mut pictures = Vec::new();
    for time in [1.0, 1.06, 2.0] {
        view.frame(&mut shell, time).unwrap();
        pictures.push(view.pixels().unwrap());
    }
    assert!(pictures[0] != pictures[1] && pictures[1] != pictures[2], "the highlight does not travel");
}

#[test]
fn panels_slide_and_a_fold_closes_part_way() {
    let folder = Folder::new("sliding");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    view.frame(&mut shell, 0.0).unwrap();
    shell.open_path(folder.0.join("src/main.rs"), OpenMode::Permanent);
    view.frame(&mut shell, 1.0).unwrap();
    let open = shell.pane_area.x;
    shell.sidebar = false;
    view.frame(&mut shell, 2.0).unwrap();
    view.frame(&mut shell, 2.1).unwrap();
    assert!(shell.pane_area.x > 0.0 && shell.pane_area.x < open, "{}", shell.pane_area.x);
    view.frame(&mut shell, 3.0).unwrap();
    assert_eq!(shell.pane_area.x, 0.0);

    // The second line opens the block of `fn main`.
    let pane = shell.workspace.active_pane();
    let rows = |shell: &mut Shell| shell.display_map(pane).unwrap().len();
    let all = rows(&mut shell);
    shell.toggle_fold(pane, 1);
    view.frame(&mut shell, 4.0).unwrap();
    view.frame(&mut shell, 4.05).unwrap();
    assert_eq!(rows(&mut shell), all, "the block is gone before it has closed");
    shot(&view, "folding");
    view.frame(&mut shell, 5.0).unwrap();
    view.frame(&mut shell, 5.1).unwrap();
    assert!(rows(&mut shell) < all);
    assert_eq!(view.verify().unwrap(), 0);

    // The frame in which a fold finishes is the last one asked for, so it has
    // to show the block shut already.
    shell.toggle_fold(pane, 1);
    view.frame(&mut shell, 6.0).unwrap();
    view.frame(&mut shell, 7.0).unwrap();
    shell.toggle_fold(pane, 1);
    view.frame(&mut shell, 8.0).unwrap();
    view.frame(&mut shell, 9.0).unwrap();
    let finished = view.pixels().unwrap();
    view.frame(&mut shell, 10.0).unwrap();
    assert!(finished == view.pixels().unwrap(), "the closed block was drawn open");
}

#[test]
fn the_palette_runs_a_command() {
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Char('P'), true, true);
    assert!(shell.palette.is_some());
    for c in "toggle drawer".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    shot(&view, "palette-typed");
    chord(&mut shell, Key::Enter, false, false);
    assert!(shell.palette.is_none() && !shell.sidebar);
    frame(&mut view, &mut shell);
}

#[test]
fn closing_changed_text_asks_first() {
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Welcome(3));
    shell.event(Event::Text('a'));
    frame(&mut view, &mut shell);
    assert!(!shell.close());
    frame(&mut view, &mut shell);
    shot(&view, "dialog");
    frame(&mut view, &mut shell);
    shot(&view, "dialog");
    click(&mut shell, Hit::DialogButton(2));
    assert!(shell.dialog.is_none());
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    let tab = shell.workspace.active().unwrap();
    click(&mut shell, Hit::TabClose(pane, tab));
    assert!(shell.dialog.is_some());
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::DialogButton(1));
    assert!(shell.workspace.active().is_none());
}

#[test]
fn code_is_coloured_once_the_highlighter_has_read_it() {
    // Grammars come with installed extensions: name a folder of them to run this.
    let Some(extensions) = std::env::var_os("LOOG_TEST_EXTENSIONS") else { return };
    let packs = crate::infrastructure::language_packs::extension_packs(Path::new(&extensions));
    let packages = crate::infrastructure::language_packs::Packages::from_directories(packs);
    let folder = Folder::new("colour");
    let registry = std::sync::Arc::new(packages.registry().unwrap());
    let mut shell = shell();
    shell.workspace.core.set_language_rules(registry, Default::default());
    shell.highlighter = Some(Worker::with_resources(std::sync::Arc::new(packages), |_| {}));
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.open_path(folder.0.join("src/main.rs"), OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    loop {
        frame(&mut view, &mut shell);
        let map = shell.display_map(pane).unwrap();
        if shell.spans(pane, &map, &[], 0.0).iter().any(|span| span.class.is_some()) {
            break;
        }
        assert!(Instant::now() < limit, "no highlighting arrived");
        std::thread::yield_now();
    }
    frame(&mut view, &mut shell);
    shot(&view, "colour");
}

#[test]
fn the_outline_lists_headings_and_follows_the_caret() {
    let folder = Folder::new("outline");
    std::fs::write(folder.0.join("guide.md"), "# Guide\n\ntext\n\n## Zebra\n\n## Apple\n\n### Deep\n").unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.open_path(folder.0.join("guide.md"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Outline(OutlineHit::Head));
    frame(&mut view, &mut shell);
    let tree = shell.outline.tree.clone();
    assert_eq!(tree.len(), 4);
    let rows = |shell: &Shell| (0..4).filter(|&node| shell.hits.rect_of(&Hit::Outline(OutlineHit::Row(node))).is_some()).count();
    assert_eq!(rows(&shell), 4);
    shot(&view, "outline");

    // A row takes the caret to its heading.
    click(&mut shell, Hit::Outline(OutlineHit::Row(2)));
    let caret = shell.workspace.active_editor().unwrap().cursor();
    assert_eq!(caret, tree.node(2).unwrap().select.start);
    assert_eq!(shell.focus, Focus::Text);

    let top = |shell: &Shell, node| shell.hits.rect_of(&Hit::Outline(OutlineHit::Row(node))).unwrap().y;
    frame(&mut view, &mut shell);
    assert!(top(&shell, 1) < top(&shell, 2));
    click(&mut shell, Hit::Outline(OutlineHit::Sort));
    frame(&mut view, &mut shell);
    assert!(top(&shell, 2) < top(&shell, 1), "Apple before Zebra");

    // The title bar names the headings around the caret, and lists from the top.
    click(&mut shell, Hit::Outline(OutlineHit::Row(3)));
    frame(&mut view, &mut shell);
    assert_eq!(shell.symbol_trail(), [0, 2, 3]);
    shot(&view, "trail");
    click(&mut shell, Hit::Trail(2));
    frame(&mut view, &mut shell);
    assert_eq!(shell.popup.take().unwrap().rows.len(), 1);
    frame(&mut view, &mut shell);
    shell.symbol_menu(10.0, 10.0, 1);
    assert_eq!(shell.popup.take().unwrap().rows.len(), 3);
    frame(&mut view, &mut shell);

    click(&mut shell, Hit::Outline(OutlineHit::Fold(0)));
    frame(&mut view, &mut shell);
    assert_eq!(rows(&shell), 1);
    click(&mut shell, Hit::Outline(OutlineHit::ExpandAll));
    frame(&mut view, &mut shell);
    assert_eq!(rows(&shell), 4);
}

#[test]
fn tabs_and_files_are_carried_between_panes() {
    let folder = Folder::new("carry");
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        std::fs::write(folder.0.join(name), name).unwrap();
    }
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    for name in ["a.txt", "b.txt", "c.txt"] {
        shell.open_path(folder.0.join(name), OpenMode::Permanent);
    }
    frame(&mut view, &mut shell);
    let first = shell.workspace.active_pane();
    let names = |shell: &Shell, pane: PaneId| {
        let labels = shell.workspace.tab_labels(pane);
        let items = shell.workspace.pane(pane).map_or(Vec::new(), |p| p.items().to_vec());
        items.iter().map(|view| labels[view].clone()).collect::<Vec<_>>()
    };
    let views = |shell: &Shell, pane: PaneId| shell.workspace.pane(pane).unwrap().items().to_vec();
    let centre = |shell: &Shell, hit: Hit| {
        let r = shell.hits.rect_of(&hit).unwrap();
        (r.x + r.w * 0.5, r.y + r.h * 0.5)
    };
    // Press on something and take it elsewhere; a picture of it on the way.
    let mut drag = |shell: &mut Shell, view: &mut Offscreen, from: (f32, f32), to: (f32, f32), picture: &str| {
        shell.event(Event::press(from.0, from.1));
        shell.event(Event::PointerMove { x: to.0, y: to.1 });
        frame(view, shell);
        if !picture.is_empty() {
            shot(view, picture);
        }
        shell.event(Event::release(to.0, to.1));
        frame(view, shell);
    };

    // Along its own strip a tab is reordered.
    let [a, _, c] = views(&shell, first)[..] else { panic!() };
    let from = centre(&shell, Hit::Tab(first, a));
    let over = centre(&shell, Hit::Tab(first, c));
    drag(&mut shell, &mut view, from, (over.0 + 20.0, over.1), "carry-reorder");
    assert_eq!(names(&shell, first), ["b.txt", "c.txt", "a.txt"]);

    // To the right edge of the pane it splits it off.
    let area = shell.pane_area_of(first).unwrap();
    let from = centre(&shell, Hit::Tab(first, a));
    drag(&mut shell, &mut view, from, (area.x + area.w - 20.0, area.y + area.h * 0.5), "carry-split");
    assert_eq!(shell.workspace.pane_count(), 2);
    assert_eq!(names(&shell, first), ["b.txt", "c.txt"]);
    let second = shell.workspace.active_pane();
    assert_eq!(names(&shell, second), ["a.txt"]);

    // Among another pane's tabs it goes where it is let go, and with Ctrl it
    // stays where it was too.
    let b = views(&shell, first)[0];
    let from = centre(&shell, Hit::Tab(first, b));
    let onto = shell.hits.rect_of(&Hit::Tab(second, a)).unwrap();
    shell.event(Event::PointerDown {
        x: from.0,
        y: from.1,
        button: Button::Primary,
        mods: Modifiers { ctrl: true, ..Default::default() },
        clicks: 1,
    });
    shell.event(Event::PointerMove { x: onto.x + 4.0, y: onto.y + 8.0 });
    frame(&mut view, &mut shell);
    shot(&view, "carry-insert");
    shell.event(Event::release(onto.x + 4.0, onto.y + 8.0));
    frame(&mut view, &mut shell);
    assert_eq!(names(&shell, second), ["b.txt", "a.txt"]);
    assert_eq!(names(&shell, first), ["b.txt", "c.txt"]);

    // A file of the tree is opened where it is let go.
    let row = shell.explorer.rows.iter().position(|row| row.name == "d.txt").unwrap();
    let from = centre(&shell, Hit::Tree(row));
    let area = shell.pane_area_of(first).unwrap();
    drag(&mut shell, &mut view, from, (area.x + area.w * 0.5, area.y + area.h * 0.5), "carry-file");
    assert_eq!(names(&shell, first), ["b.txt", "c.txt", "d.txt"]);

    // Escape leaves what is carried where it was.
    let d = views(&shell, first)[2];
    let from = centre(&shell, Hit::Tab(first, d));
    shell.event(Event::press(from.0, from.1));
    shell.event(Event::PointerMove { x: area.x + 20.0, y: area.y + area.h * 0.5 });
    chord(&mut shell, Key::Escape, false, false);
    shell.event(Event::release(area.x + 20.0, area.y + area.h * 0.5));
    frame(&mut view, &mut shell);
    assert_eq!(shell.workspace.pane_count(), 2);
}

#[test]
fn find_replaces_and_search_opens_what_it_finds() {
    let folder = Folder::new("find");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.open_path(folder.0.join("notes.txt"), OpenMode::Permanent);
    frame(&mut view, &mut shell);

    chord(&mut shell, Key::Char('F'), true, false);
    assert_eq!(shell.focus, Focus::Find);
    shell.event(Event::Text('o'));
    frame(&mut view, &mut shell);
    assert_eq!(shell.find.as_ref().unwrap().matches.len(), 2);
    click(&mut shell, Hit::ReplaceToggle);
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::ReplaceField);
    shell.event(Event::Text('0'));
    frame(&mut view, &mut shell);
    shot(&view, "find");
    let placed = |hit: Hit| shell.hits.rect_of(&hit).unwrap();
    // The options stand against the arrows, with no room left between.
    let (regex, up) = (placed(Hit::FindOption(2)), placed(Hit::FindPrevious));
    assert!(up.x - regex.x - regex.w < 4.0, "{regex:?} {up:?}");
    click(&mut shell, Hit::ReplaceAll);
    assert_eq!(shell.workspace.active_editor().unwrap().text(), "0ne\ntw0\n");
    chord(&mut shell, Key::Escape, false, false);
    assert!(shell.find.is_none() && shell.focus == Focus::Text);
    chord(&mut shell, Key::Char('Z'), true, false);
    assert_eq!(shell.workspace.active_editor().unwrap().text(), "one\ntwo\n", "one undo");

    chord(&mut shell, Key::Char('F'), true, true);
    assert_eq!(shell.focus, Focus::Query);
    for c in "answer".chars() {
        shell.event(Event::Text(c));
    }
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while !shell.search.results().complete {
        shell.event(Event::Woken);
        assert!(Instant::now() < limit, "the search did not finish");
        std::thread::yield_now();
    }
    frame(&mut view, &mut shell);
    shot(&view, "search");
    assert_eq!(shell.search.results().matches, 2, "{:?}", shell.search.model.status().error);
    click(&mut shell, Hit::SearchRow(1));
    frame(&mut view, &mut shell);
    assert!(shell.workspace.active_path().unwrap().ends_with("main.rs"));
    let editor = shell.workspace.active_editor().unwrap();
    assert_eq!(editor.selected_text(), Some("answer"));
}

#[test]
fn a_terminal_runs_what_is_typed_into_it() {
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.terminals.shell = crate::features::terminal::ShellKind::Cmd;
    chord(&mut shell, Key::Char('`'), true, false);
    assert!(shell.terminals.open && shell.focus == Focus::Terminal);
    frame(&mut view, &mut shell);
    for c in "echo loog-%OS%".chars() {
        shell.event(Event::Text(c));
    }
    chord(&mut shell, Key::Enter, false, false);
    let limit = Instant::now() + std::time::Duration::from_secs(20);
    loop {
        frame(&mut view, &mut shell);
        let terminal = shell.terminals.active().unwrap();
        terminal.press_selection(0, 0, 0, false);
        terminal.extend_selection(20, 60);
        let text = terminal.selected_text().unwrap_or_default();
        terminal.clear_selection();
        if text.contains("loog-Windows_NT") {
            break;
        }
        assert!(Instant::now() < limit, "no answer from the shell: {text:?}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    shot(&view, "terminal");

    // Ctrl+F searches the output; Escape gives the keys back to the shell.
    chord(&mut shell, Key::Char('F'), true, false);
    assert_eq!(shell.focus, Focus::TerminalFind);
    for c in "loog-Win".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    assert!(shell.terminals.find.as_ref().unwrap().status.total >= 1);
    shot(&view, "terminal-find");
    chord(&mut shell, Key::Escape, false, false);
    assert!(shell.terminals.find.is_none() && shell.focus == Focus::Terminal);

    // Copying ends the selection, so that the next Ctrl+C can interrupt.
    let terminal = shell.terminals.active().unwrap();
    terminal.press_selection(0, 0, 0, false);
    terminal.extend_selection(0, 5);
    assert!(shell.take_terminal_selection().is_some());
    assert!(shell.take_terminal_selection().is_none());

    // A split shows two screens side by side.
    click(&mut shell, Hit::TerminalTool(super::terminal::Tool::Split));
    frame(&mut view, &mut shell);
    assert_eq!(shell.terminals.grids.len(), 2);
    // The edge between them stands upright, where the screens meet.
    let meet = shell.terminals.grids[1].1.x - 8.0;
    let ids: Vec<u64> = shell.terminals.grids.iter().map(|grid| grid.0).collect();
    let edge = shell.hits.rect_of(&Hit::TerminalSplitSash(ids[0], ids[1])).unwrap();
    assert!(edge.h > edge.w && (edge.x + edge.w * 0.5 - meet).abs() < 1.0, "{edge:?} at {meet}");
    // Of a split there is one find box, over the pane last clicked.
    click(&mut shell, Hit::TerminalTool(super::terminal::Tool::Find));
    for c in "loog".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    let searched = shell.terminals.find.as_ref().unwrap().target;
    let &(other, screen) = shell.terminals.grids.iter().find(|grid| grid.0 != searched).unwrap();
    let (x, y) = (screen.x + 20.0, screen.y + screen.h - 20.0);
    shell.event(Event::press(x, y));
    shell.event(Event::release(x, y));
    frame(&mut view, &mut shell);
    let find = shell.terminals.find.as_ref().unwrap();
    assert!(find.target == other && find.field.text() == "loog");
    // A held pointer selects the words of the box.
    frame(&mut view, &mut shell);
    let field = shell.hits.rect_of(&Hit::TerminalFindField).unwrap();
    let y = field.y + field.h * 0.5;
    shell.event(Event::press(field.x + 9.0, y));
    shell.event(Event::PointerMove { x: field.x + field.w, y });
    shell.event(Event::release(field.x + field.w, y));
    assert_eq!(shell.terminals.find.as_ref().unwrap().field.edit.selection(), 0..4);
    assert_eq!(shell.focus, Focus::TerminalFind);
    chord(&mut shell, Key::Escape, false, false);
    frame(&mut view, &mut shell);
    // A header button's menu ends where the button does.
    for tool in [super::terminal::Tool::Shells, super::terminal::Tool::More] {
        let button = shell.hits.rect_of(&Hit::TerminalTool(tool)).unwrap();
        click(&mut shell, Hit::TerminalTool(tool));
        let area = shell.popup.as_ref().expect("a menu").area(shell.window);
        assert!((area.x + area.w - button.x - button.w).abs() < 1.0, "{area:?} of {button:?}");
        assert!(area.y >= button.y + button.h || area.y + area.h <= button.y, "{area:?} of {button:?}");
        shot(&view, "terminal-menu-before");
        frame(&mut view, &mut shell);
        shot(&view, if tool == super::terminal::Tool::Shells { "terminal-shells" } else { "terminal-more" });
        chord(&mut shell, Key::Escape, false, false);
        frame(&mut view, &mut shell);
    }
    let first = shell.terminals.model.tabs()[0].id();
    shell.run(Command::Terminal(super::terminal::TerminalAct::Rename(first)));
    for c in "build".chars() {
        shell.event(Event::Text(c));
    }
    chord(&mut shell, Key::Enter, false, false);
    assert_eq!(shell.terminals.model.tabs()[0].title().as_deref(), Some("build"));
    // A tab dragged past its neighbour changes places with it, and stays
    // beside it on screen.
    let order = shell.terminals.ids();
    let first_tab = shell.hits.rect_of(&Hit::TerminalTab(order[0])).unwrap();
    let second_tab = shell.hits.rect_of(&Hit::TerminalTab(order[1])).unwrap();
    let (x, y) = (first_tab.x + 10.0, first_tab.y + first_tab.h * 0.5);
    shell.event(Event::press(x, y));
    shell.event(Event::PointerMove { x: second_tab.x + second_tab.w, y });
    frame(&mut view, &mut shell);
    shot(&view, "terminal-drag");
    assert_eq!(shell.terminals.ids(), order, "nothing moves until let go");
    shell.event(Event::release(second_tab.x + second_tab.w, y));
    frame(&mut view, &mut shell);
    assert_eq!(shell.terminals.ids(), [order[1], order[0]]);
    assert_eq!(shell.terminals.group().len(), 2);
    assert!(shell.terminals.model.move_to(order[0], 0));
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::TerminalTool(super::terminal::Tool::Maximize));
    frame(&mut view, &mut shell);
    assert!(shell.terminals.maximized);
    // Maximized, the panel begins where the title bar ends and reaches the
    // status bar.
    let top = shell.hits.rect_of(&Hit::TerminalSash).unwrap();
    let grid = shell.terminals.grids[0].1;
    assert_eq!(top.y + top.h * 0.5, crate::ui::theme::TITLE_H);
    assert_eq!(grid.y + grid.h, HEIGHT as f32 - crate::ui::theme::STATUS_H);
    shot(&view, "terminal-split");
    // One line, not two, parts the title bar from the maximized panel.
    let pixels = view.pixels().unwrap();
    let pixel = |y: usize| {
        let at = (y * WIDTH as usize + WIDTH as usize / 2) * 4;
        pixels[at..at + 3].to_vec()
    };
    let title = crate::ui::theme::TITLE_H as usize;
    assert_ne!(pixel(title - 1), pixel(title - 2), "the title bar's line");
    assert_eq!(pixel(title), pixel(title + 1), "no second line under it");
    click(&mut shell, Hit::TerminalTool(super::terminal::Tool::Maximize));
    let second = shell.terminals.model.active_id().unwrap();
    shell.run(Command::Terminal(super::terminal::TerminalAct::Close(second)));
    frame(&mut view, &mut shell);

    click(&mut shell, Hit::TerminalTool(super::terminal::Tool::New));
    frame(&mut view, &mut shell);
    assert_eq!(shell.terminals.model.tabs().len(), 2);
    for _ in 0..2 {
        let id = shell.terminals.model.active_id().unwrap();
        click(&mut shell, Hit::TerminalClose(id));
        frame(&mut view, &mut shell);
    }
    assert!(!shell.terminals.open && shell.focus == Focus::Text);
}

/// The diff in front, once it has been read.
fn read_diff(shell: &Shell) -> Option<std::sync::Arc<crate::features::git::diff_document::DiffDocument>> {
    let view = shell.diff_shown()?;
    let read = !shell.git.views.get(&view)?.loading;
    read.then(|| shell.workspace.diff_tab(view)).flatten()
}

fn first_block(shell: &Shell) -> crate::features::git::diff_document::ChangeBlock {
    read_diff(shell).expect("a diff").sections.as_ref().unwrap()[0].document.blocks[0]
}

#[test]
fn a_change_is_read_as_a_diff_and_committed() {
    let folder = Folder::new("git");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&folder.0)
            .args(args)
            .output()
            .expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    std::fs::write(folder.0.join("notes.txt"), "one\nthree\n").unwrap();

    let mut shell = shell();
    shell.git.split = true;
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    // `start` is not called here, so there is no waker: look until it arrives.
    shell.git.watch(vec![folder.0.clone()], None);
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Char('G'), true, true);
    assert_eq!(shell.focus, Focus::Commit);
    let wait = |shell: &mut Shell, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        while !done(shell) {
            shell.event(Event::Woken);
            assert!(Instant::now() < limit, "git did not answer: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut shell, &|s| s.git.entries.len() == 1);
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Change(0));
    wait(&mut shell, &|s| read_diff(s).is_some());
    frame(&mut view, &mut shell);
    // Every change of the repository is in one tab, each file under its heading.
    let pane = shell.workspace.active_pane();
    assert!(read_diff(&shell).unwrap().sections.is_some());

    // The diff is read side by side or in one column, and its text copies.
    shot(&view, "diff-split");
    // All changes name no file, so the title bar shows no path.
    assert!(shell.hits.rect_of(&Hit::Path(0)).is_none());
    let heading = shell.hits.rect_of(&Hit::DiffHeading(pane, 0)).unwrap();
    shell.event(Event::PointerMove { x: heading.x + 200.0, y: heading.y + 10.0 });
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "diff-heading-hover");
    // Beside its button a block lights up, and a press holds it and lets go.
    let discard = shell.hits.rect_of(&Hit::DiffDiscard(pane, 0, 0)).unwrap();
    let (x, y) = (discard.x - 8.0, discard.y + discard.h * 0.5);
    let view_id = shell.diff_shown().unwrap();
    shell.event(Event::PointerMove { x, y });
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "diff-hover");
    assert_eq!(shell.hits.at(x, y), Some(Hit::DiffChange(pane)));
    for held in [Some((0, 0)), None] {
        shell.event(Event::press(x, y));
        shell.event(Event::release(x, y));
        frame(&mut view, &mut shell);
        assert_eq!(shell.git.views[&view_id].locked, held);
    }
    click(&mut shell, Hit::DiffLayout(false));
    frame(&mut view, &mut shell);
    shot(&view, "diff-inline");
    let column = Hit::DiffColumn(pane, crate::features::git::diff_selection::DiffSide::New);
    click(&mut shell, column);
    chord(&mut shell, Key::Char('A'), true, false);
    assert!(shell.copy_diff().is_some_and(|text| text.contains("three")));
    click(&mut shell, Hit::DiffStep(pane, true));
    frame(&mut view, &mut shell);
    // A file folds under its heading, pressed at its path: the buttons of a
    // narrow pane reach the middle.
    let heading = shell.hits.rect_of(&Hit::DiffHeading(pane, 0)).expect("a heading");
    let (x, y) = (heading.x + 90.0, heading.y + heading.h * 0.5);
    shell.event(Event::press(x, y));
    shell.event(Event::release(x, y));
    frame(&mut view, &mut shell);
    // The frame the fold ends on shows it shut: nothing asks for another.
    let at = TIME.get() + 1.0;
    view.frame(&mut shell, at).unwrap();
    view.frame(&mut shell, at + 1.0).unwrap();
    TIME.set(at + 2.0);
    assert!(shell.hits.rect_of(&Hit::DiffTick(pane, 0, 0)).is_none());
    click(&mut shell, Hit::DiffFoldAll(pane));
    frame(&mut view, &mut shell);
    // A block is left out of the next commit, and taken back.
    click(&mut shell, Hit::DiffTick(pane, 0, 0));
    frame(&mut view, &mut shell);
    assert!(!shell.git.choices.takes_block(Path::new("notes.txt"), false, &first_block(&shell)));
    click(&mut shell, Hit::DiffTick(pane, 0, 0));
    frame(&mut view, &mut shell);
    assert!(shell.git.choices.takes_block(Path::new("notes.txt"), false, &first_block(&shell)));
    click(&mut shell, Hit::DiffLayout(true));
    frame(&mut view, &mut shell);
    // One line of a block alone: the block is then taken in part.
    let state = |shell: &Shell| {
        shell.git.choices.block_state(Path::new("notes.txt"), false, &first_block(shell))
    };
    click(&mut shell, Hit::DiffLine(pane, 0, 0, 0));
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert_eq!(state(&shell), crate::features::git::commit_selection::CheckState::Partial);
    shot(&view, "diff-lines-split");
    click(&mut shell, Hit::DiffLayout(false));
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "diff-lines-inline");
    click(&mut shell, Hit::DiffLayout(true));
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::DiffLine(pane, 0, 0, 0));
    frame(&mut view, &mut shell);
    assert_eq!(state(&shell), crate::features::git::commit_selection::CheckState::Checked);
    // Held and drawn across, the press does the same to each line it passes.
    let [from, to] = [0, 1].map(|line| shell.hits.rect_of(&Hit::DiffLine(pane, 0, 0, line)).unwrap());
    shell.event(Event::press(from.x + 4.0, from.y + 4.0));
    shell.event(Event::PointerMove { x: to.x + 4.0, y: to.y + 4.0 });
    shell.event(Event::release(to.x + 4.0, to.y + 4.0));
    frame(&mut view, &mut shell);
    assert_eq!(state(&shell), crate::features::git::commit_selection::CheckState::Unchecked);
    click(&mut shell, Hit::DiffTick(pane, 0, 0));
    frame(&mut view, &mut shell);
    // A change of spacing alone is gone once spacing is ignored, and nothing
    // is chosen from a diff read that way.
    std::fs::write(folder.0.join("notes.txt"), "  one\nthree\n").unwrap();
    shell.git.refresh();
    wait(&mut shell, &|s| read_diff(s).is_some_and(|d| d.sections.as_ref().is_some_and(|f| f[0].document.additions() == 2)));
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::DiffSpace);
    wait(&mut shell, &|s| read_diff(s).is_some_and(|d| d.sections.as_ref().is_some_and(|f| f[0].document.additions() == 1)));
    frame(&mut view, &mut shell);
    assert!(shell.hits.rect_of(&Hit::DiffTick(pane, 0, 0)).is_none());
    shot(&view, "diff-ignore-space");
    click(&mut shell, Hit::DiffSpace);
    std::fs::write(folder.0.join("notes.txt"), "one\nthree\n").unwrap();
    shell.git.refresh();
    wait(&mut shell, &|s| read_diff(s).is_some_and(|d| d.sections.as_ref().is_some_and(|f| f[0].document.additions() == 1)));
    frame(&mut view, &mut shell);

    // Dragged to the edge of a pane, a change opens beside it on its own.
    let from = shell.hits.rect_of(&Hit::Change(0)).unwrap();
    let area = shell.pane_area_of(pane).unwrap();
    let (x, y) = (area.x + area.w - 20.0, area.y + area.h * 0.5);
    shell.event(Event::press(from.x + 40.0, from.y + from.h * 0.5));
    shell.event(Event::PointerMove { x, y });
    shell.event(Event::release(x, y));
    wait(&mut shell, &|s| read_diff(s).is_some_and(|d| d.sections.is_none()));
    frame(&mut view, &mut shell);
    assert_eq!(shell.workspace.core.layout().leaves().len(), 2);
    shot(&view, "diff-beside");
    let beside = shell.workspace.active_pane();
    shell.workspace.close_pane(beside);
    frame(&mut view, &mut shell);

    // A changed file is ticked for the commit, and unticking it blocks one.
    assert!(shell.git.blocked().is_some(), "no message yet");
    click(&mut shell, Hit::CommitField);
    for c in "second".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert!(shell.git.blocked().is_none());
    click(&mut shell, Hit::ChangeTick(0));
    assert!(shell.git.blocked().is_some(), "nothing ticked");
    click(&mut shell, Hit::ChangesTick);
    assert!(shell.git.blocked().is_none());
    // A new file under a folder starts unticked.
    std::fs::create_dir_all(folder.0.join("deep/er")).unwrap();
    std::fs::write(folder.0.join("deep/er/new.txt"), "new\n").unwrap();
    shell.git.refresh();
    wait(&mut shell, &|s| s.git.entries.len() == 2);
    click(&mut shell, Hit::ChangesTree);
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "changes-tree");

    // A folder shuts over a few frames, and settles.
    click(&mut shell, Hit::Folder(0));
    let at = TIME.get();
    TIME.set(at + 1.0);
    view.frame(&mut shell, at).unwrap();
    view.frame(&mut shell, at + 0.05).unwrap();
    assert!(shell.git.turning.is_some(), "still on its way");
    shot(&view, "changes-shutting");
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert!(shell.git.turning.is_none() && shell.git.rows.len() == 2);
    click(&mut shell, Hit::Folder(0));
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert_eq!(shell.git.rows.len(), 3);
    click(&mut shell, Hit::ChangesTree);
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "changes-list");
    click(&mut shell, Hit::CommitOptions);
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "changes-options");
    shell.popup = None;
    frame(&mut view, &mut shell);
    // The new file is left out, so it stays after the commit.
    click(&mut shell, Hit::Commit);
    wait(&mut shell, &|s| !s.git.busy && s.git.entries.len() == 1);
    assert!(shell.git.message.text().is_empty(), "{:?}", shell.git.error);
    assert!(git(&["show", "--name-only", "--format=%s"]).starts_with("second\n\nnotes.txt"));

    // The history lists the commit, and a commit its files.
    shell.run(Command::Do(Action::ToggleGitPanel));
    let limit = Instant::now() + std::time::Duration::from_secs(20);
    while shell.hits.rect_of(&Hit::History(history::HistoryHit::Commit(0))).is_none() {
        frame(&mut view, &mut shell);
        assert!(Instant::now() < limit, "the log did not arrive");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(&mut shell, Hit::History(history::HistoryHit::Commit(0)));
    while shell.hits.rect_of(&Hit::History(history::HistoryHit::File(0))).is_none() {
        frame(&mut view, &mut shell);
        assert!(Instant::now() < limit, "the commit did not arrive");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(&mut shell, Hit::History(history::HistoryHit::File(0)));
    wait(&mut shell, &|s| read_diff(s).is_some_and(|d| d.revision.is_some() && d.sections.is_some()));
    frame(&mut view, &mut shell);
    // While only a commit is read, the drawer lists its files.
    assert!(shell.shown_commit().is_some());
    assert!(shell.hits.rect_of(&Hit::Commit).is_none() && shell.hits.rect_of(&Hit::ChangeTick(0)).is_none());
    click(&mut shell, Hit::CommitFile(0));
    frame(&mut view, &mut shell);
    assert!(shell.git.commit.selected.is_some());
    shot(&view, "history");
    // With the drawer shut there is room for the refs.
    chord(&mut shell, Key::Char('G'), true, true);
    frame(&mut view, &mut shell);
    assert!(shell.hits.rect_of(&Hit::History(history::HistoryHit::Ref(0))).is_some());
    shot(&view, "history-wide");
    chord(&mut shell, Key::Char('G'), true, true);
    crate::features::output::app_log(crate::features::output::Level::Warn, "a line of output");
    shell.run(Command::Do(Action::ToggleOutput));
    frame(&mut view, &mut shell);
    shot(&view, "output");
    shell.run(Command::Do(Action::ToggleOutput));
    assert!(!shell.terminals.open);

    // The changes come back once the commit's tab is gone.
    let (front, commit) = (shell.workspace.active_pane(), shell.diff_shown().unwrap());
    shell.workspace.close_item(front, commit);
    frame(&mut view, &mut shell);
    assert!(shell.shown_commit().is_none());

    std::fs::write(folder.0.join("notes.txt"), "one\nfour\n").unwrap();
    shell.git.refresh();
    wait(&mut shell, &|s| s.git.entries.iter().any(|e| e.request.path.ends_with("notes.txt")));
    let changed = shell.git.entries.iter().position(|e| e.request.path.ends_with("notes.txt")).unwrap();
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Change(changed));
    wait(&mut shell, &|s| read_diff(s).is_some_and(|d| d.revision.is_none() && d.sections.as_ref().is_some_and(|f| f.len() == 2)));
    frame(&mut view, &mut shell);
    let front = shell.workspace.active_pane();
    // A card the resting pointer left open takes the press over what it covers.
    shell.event(Event::PointerLeave);
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::DiffDiscard(front, 0, 0));
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::DialogButton(1));
    wait(&mut shell, &|s| !s.git.busy && !s.git.entries.iter().any(|e| e.request.path.ends_with("notes.txt")));
    assert_eq!(std::fs::read_to_string(folder.0.join("notes.txt")).unwrap().replace('\r', ""), "one\nthree\n");
    // The open changes are read again, and no longer hold the file.
    wait(&mut shell, &|s| read_diff(s).is_some_and(|d| d.sections.as_ref().is_some_and(|f| f.len() == 1)));

    git(&["branch", "other"]);
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Branch);
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Enter, false, false);
    wait(&mut shell, &|s| !s.git.busy);
    assert_eq!(git(&["branch", "--show-current"]).trim(), "other", "{:?}", shell.git.error);
}

#[test]
fn the_file_list_makes_and_renames_files() {
    let folder = Folder::new("files");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let type_name = |shell: &mut Shell, name: &str| {
        for c in name.chars() {
            shell.event(Event::Text(c));
        }
        chord(shell, Key::Enter, false, false);
    };
    shell.run(Command::Name(files::Naming::File(folder.0.clone())));
    frame(&mut view, &mut shell);
    type_name(&mut shell, "new.txt");
    assert!(folder.0.join("new.txt").is_file());
    assert!(shell.workspace.active_path().unwrap().ends_with("new.txt"));

    shell.run(Command::Name(files::Naming::Rename(folder.0.join("new.txt"))));
    frame(&mut view, &mut shell);
    type_name(&mut shell, "renamed.txt");
    assert!(folder.0.join("renamed.txt").is_file() && !folder.0.join("new.txt").exists());
    assert!(shell.workspace.active_path().unwrap().ends_with("renamed.txt"), "the tab follows");

    shell.run(Command::Name(files::Naming::File(folder.0.clone())));
    frame(&mut view, &mut shell);
    type_name(&mut shell, "notes.txt");
    assert!(shell.prompt.is_some(), "a taken name is refused");
    chord(&mut shell, Key::Escape, false, false);

    // Only as far as the question: the test leaves the Recycle Bin alone.
    shell.focus = Focus::Tree;
    shell.explorer.selected = Some(folder.0.join("renamed.txt"));
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Delete, false, false);
    assert!(shell.dialog.is_some() && folder.0.join("renamed.txt").is_file());
}

fn range(line: u32, from: u32, to: u32) -> serde_json::Value {
    serde_json::json!({ "start": { "line": line, "character": from }, "end": { "line": line, "character": to } })
}

fn item(path: &Path) -> serde_json::Value {
    serde_json::json!({
        "name": "caller", "kind": 12,
        "uri": crate::features::language_service::uri::file_uri(path).unwrap(),
        "range": range(1, 0, 7), "selectionRange": range(1, 3, 7),
    })
}

/// A language server that answers at once with fixed replies.
struct Fake(PathBuf);

impl crate::app::language_services::ExternalAnswers for Fake {
    fn expected(&self, _spec: &crate::features::providers::RequestSpec) -> usize {
        1
    }

    fn ask(
        &self,
        spec: crate::features::providers::RequestSpec,
        _expected: usize,
        sink: crate::features::providers::PartSink,
    ) -> Option<crate::features::providers::Cancellation> {
        use crate::features::providers::{Feature, Part, PositionEncoding};
        let value = match spec.feature {
            Feature::Completion => serde_json::json!([{ "label": "another", "kind": 3 }, { "label": "answer", "kind": 6 }]),
            Feature::Hover => serde_json::json!({ "contents": "```rust\nfake::inner\n```\n\n```rust\nlet answer: i32\n```\n\n---\n\nVim's modes over a text. A key, the text and the caret go in, a `Step` comes out.\nAll offsets are bytes of the text." }),
            Feature::Definition => serde_json::json!({
                "uri": crate::features::language_service::uri::file_uri(&self.0).unwrap(),
                "range": {
                    "start": { "line": 2, "character": 8 },
                    "end": { "line": 2, "character": 14 },
                },
            }),
            Feature::DocumentSymbol => serde_json::json!([{
                "name": "main",
                "kind": 12,
                "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 4, "character": 1 } },
                "selectionRange": { "start": { "line": 1, "character": 3 }, "end": { "line": 1, "character": 7 } },
            }]),
            Feature::Formatting => serde_json::json!([{
                "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 0 } },
                "newText": "// formatted\n",
            }]),
            Feature::Rename => serde_json::json!({ "changes": {
                (crate::features::language_service::uri::file_uri(&self.0).unwrap()): [{
                    "range": { "start": { "line": 1, "character": 3 }, "end": { "line": 1, "character": 7 } },
                    "newText": spec.extra["newName"],
                }],
            }}),
            Feature::CodeAction => serde_json::json!([{
                "title": "Add a note",
                "edit": { "changes": { (crate::features::language_service::uri::file_uri(&self.0).unwrap()): [{
                    "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                    "newText": "// noted\n",
                }]}},
            }]),
            Feature::References => serde_json::json!([
                { "uri": crate::features::language_service::uri::file_uri(&self.0).unwrap(), "range": range(2, 8, 14) },
                { "uri": crate::features::language_service::uri::file_uri(&self.0).unwrap(), "range": range(3, 4, 10) },
            ]),
            Feature::Declaration => serde_json::json!({
                "uri": crate::features::language_service::uri::file_uri(&self.0).unwrap(),
                "range": range(1, 3, 7),
            }),
            Feature::SelectionRange => serde_json::json!([{ "range": range(2, 8, 14), "parent": { "range": range(2, 4, 19) } }]),
            Feature::RangeFormatting => serde_json::json!([{ "range": range(2, 4, 4), "newText": "// ranged\n    " }]),
            Feature::SignatureHelp => serde_json::json!({ "signatures": [{ "label": "f(a)" }, { "label": "f(a, b)" }] }),
            Feature::PrepareCallHierarchy => serde_json::json!([item(&self.0)]),
            Feature::IncomingCalls => serde_json::json!([{ "from": item(&self.0), "fromRanges": [] }]),
            Feature::CodeLens => serde_json::json!([{ "range": range(1, 0, 0), "command": { "title": "Run main", "command": "fake.run" } }]),
            Feature::WorkspaceSymbol => serde_json::json!([{ "name": "main", "kind": 12, "location": {
                "uri": crate::features::language_service::uri::file_uri(&self.0).unwrap(),
                "range": range(1, 3, 7),
            }}]),
            Feature::PrepareRename => serde_json::json!({ "range": range(1, 3, 7), "placeholder": "main" }),
            Feature::DocumentHighlight => serde_json::json!([{ "range": range(2, 8, 14) }, { "range": range(3, 15, 21) }]),
            Feature::FoldingRange => serde_json::json!([{ "startLine": 2, "endLine": 3 }]),
            Feature::InlayHint => serde_json::json!([{ "position": { "line": 2, "character": 14 }, "label": ": i32" }]),
            Feature::CompletionResolve => serde_json::json!({ "label": "answer", "kind": 6, "detail": "let answer: i32", "documentation": { "kind": "markdown", "value": "The **answer** to everything.\n\n```rust\nlet answer = 42;\n```" }, "additionalTextEdits": [{ "range": range(0, 0, 0), "newText": "use fake::answer;\n" }] }),
            _ => serde_json::Value::Null,
        };
        sink.deliver(Some(Part {
            instance: 1,
            server: "fake".into(),
            rank: 0,
            encoding: PositionEncoding::Utf16,
            value,
        }));
        None
    }
}

#[test]
fn a_language_server_marks_completes_describes_and_leads_to_definitions() {
    use crate::features::language_service::diagnostics::{Diagnostic, Severity};
    let folder = Folder::new("language");
    let main = folder.0.join("src/main.rs");
    let mut shell = shell();
    let services = crate::ui::services::Services::offline();
    let language = services.language();
    language.set_external(std::sync::Arc::new(Fake(main.clone())));
    shell.language.services = Some(services);
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(main, OpenMode::Permanent);

    let file = shell.workspace.pane_document(shell.workspace.active_pane()).unwrap();
    let document = &shell.workspace.core.documents[&file];
    let text = document.buffer.text_snapshot();
    let at = text.find("answer").unwrap();
    language.publish_external(
        7,
        document.meta.resource.clone(),
        document.stamp(file),
        text.clone(),
        std::sync::Arc::from([Diagnostic {
            range: at..at + 6,
            severity: Severity::Warning,
            message: "unused variable: `answer`".into(),
            source: Some("rustc".into()),
            code: Some("unused_variables".into()),
            documentation_url: None,
        }]),
    );
    assert_eq!(shell.problem_counts(), (0, 1, 0));
    shell.run(Command::Do(Action::ToggleProblems));
    frame(&mut view, &mut shell);
    shot(&view, "problems");
    assert!(shell.picker_open());
    chord(&mut shell, Key::Escape, false, false);
    let pane = shell.workspace.active_pane();
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(at + 2));
    frame(&mut view, &mut shell);

    shell.show_hover();
    for _ in 0..4 {
        shell.event(Event::Tick);
        frame(&mut view, &mut shell);
    }
    shell.event(Event::Tick);
    frame(&mut view, &mut shell);
    shot(&view, "hover");

    // Its words are dragged over, taken by the word, and all at once.
    let taken = |shell: &mut Shell| loog_render::App::copy(shell, false).unwrap_or_default();
    let spot = |shell: &Shell, word: &str| {
        let said = &shell.language.info.as_ref().unwrap().said;
        let from = said.text.find(word).unwrap();
        let mark = said.marks(from..from + word.len())[0];
        (mark.x + 1.0, mark.y + mark.h * 0.5, mark.x + mark.w - 1.0)
    };
    let press = |shell: &mut Shell, x: f32, y: f32, clicks: u8| {
        shell.event(Event::PointerDown { x, y, button: Button::Primary, mods: Modifiers::default(), clicks });
    };
    let (x, y, to) = spot(&shell, "answer: i32");
    press(&mut shell, x, y, 1);
    shell.event(Event::PointerMove { x: to, y });
    shell.event(Event::PointerUp { x: to, y, button: Button::Primary });
    frame(&mut view, &mut shell);
    assert_eq!(taken(&mut shell), "answer: i32");
    shot(&view, "hover-selected");
    let (x, y, _) = spot(&shell, "caret");
    press(&mut shell, x + 4.0, y, 2);
    shell.event(Event::PointerUp { x: x + 4.0, y, button: Button::Primary });
    assert_eq!(taken(&mut shell), "caret");
    chord(&mut shell, Key::Char('a'), true, false);
    assert!(taken(&mut shell).starts_with("unused variable") && taken(&mut shell).ends_with("bytes of the text."));

    // Long documentation scrolls to its end and no further.
    let long = format!("{}```rust\nassert!(!esc.is_ascii_digit());\n```", "A paragraph of what it does.\n\n".repeat(40));
    shell.language.info.as_mut().unwrap().say(&long);
    for _ in 0..3 {
        frame(&mut view, &mut shell);
    }
    for _ in 0..60 {
        shell.scroll_hover(1.0);
    }
    frame(&mut view, &mut shell);
    shot(&view, "hover-end");
    let said = &shell.language.info.as_ref().unwrap().said;
    let last = said.marks(said.text.find("assert!").unwrap()..said.text.len());
    let (area, last) = (said.area, last.last().copied().unwrap());
    assert!(last.y + last.h <= area.y + area.h && last.y + last.h > area.y + area.h - 40.0, "{last:?} in {area:?}");
    chord(&mut shell, Key::Escape, false, false);
    shell.show_hover();
    frame(&mut view, &mut shell);
    shot(&view, "hover-diagnostic");
    for _ in 0..4 {
        shell.event(Event::Tick);
        frame(&mut view, &mut shell);
    }

    // The card stays while the pointer moves along its word, and crosses to it.
    let line = shell.code.line_height;
    let (x, y) = shell.point_of(pane, at).unwrap();
    let (end, _) = shell.point_of(pane, at + 6).unwrap();
    for (x, y) in [(x + 1.0, y + 4.0), (end - 2.0, y + 4.0), (x + 4.0, y + line + 2.0), (x + 40.0, y + line + 30.0), (x + 120.0, y + line + 60.0)] {
        shell.event(Event::PointerMove { x, y });
        shell.event(Event::Tick);
        frame(&mut view, &mut shell);
        assert!(shell.language.info.is_some(), "the card left at {x}, {y}");
    }
    // Away from both, it goes.
    shell.event(Event::PointerMove { x: 4.0, y: y + 4.0 });
    frame(&mut view, &mut shell);
    assert!(shell.language.info.is_none());
    // The blank past a line's end is no word of it.
    assert_eq!(shell.offset_at_pointer(pane, x + 40.0, y + 4.0), Some(at + 6));
    assert_eq!(shell.offset_at_pointer(pane, x + 600.0, y + 4.0), None);
    assert_eq!(shell.offset_at_pointer(pane, x, y + line * 30.0), None);
    // Leaving the window, moving the caret and scrolling put the card away.
    let shown = |shell: &mut Shell, view: &mut Offscreen| {
        shell.show_hover();
        for _ in 0..4 {
            shell.event(Event::Tick);
            frame(view, shell);
        }
        assert!(shell.language.info.is_some());
    };
    shown(&mut shell, &mut view);
    shell.event(Event::PointerLeave);
    assert!(shell.language.info.is_none(), "left the window");
    shown(&mut shell, &mut view);
    chord(&mut shell, Key::Right, false, false);
    frame(&mut view, &mut shell);
    assert!(shell.language.info.is_none(), "the caret moved");
    chord(&mut shell, Key::Left, false, false);
    shown(&mut shell, &mut view);
    let (across, down) = shell.workspace.scroll(pane);
    shell.workspace.core.set_scroll(pane, across, down + line);
    frame(&mut view, &mut shell);
    assert!(shell.language.info.is_none(), "the text scrolled");
    shell.workspace.core.set_scroll(pane, across, down);
    shown(&mut shell, &mut view);

    chord(&mut shell, Key::Escape, false, false);
    chord(&mut shell, Key::F(12), false, false);
    shell.event(Event::Tick);
    assert_eq!(shell.workspace.active_editor().unwrap().selected_text(), Some("answer"));

    let end = text.find("42;").unwrap() + 3;
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(end));
    chord(&mut shell, Key::Enter, false, false);
    for typed in "an".chars() {
        shell.event(Event::Text(typed));
    }
    shell.event(Event::Tick);
    frame(&mut view, &mut shell);
    for _ in 0..4 {
        shell.event(Event::Tick);
        frame(&mut view, &mut shell);
    }
    shot(&view, "completion");
    chord(&mut shell, Key::Enter, false, false);
    let after = shell.workspace.active_editor().unwrap().buffer().text().to_owned();
    assert!(after.contains("42;\n    another\n") || after.contains("42;\n    answer\n"), "{after}");
    // The list was read about long enough for the item's own edit to arrive;
    // the positions the server gives below are of the text without it.
    let import = "use fake::answer;\n";
    assert!(after.starts_with(import), "{after}");
    let _ = shell.workspace.active_editor_mut().unwrap().replace(0..import.len(), "", loog_editor_core::text::EditKind::Other);

    // The Outline section lists what the server says the file holds.
    shell.run(Command::Do(Action::OpenOutline));
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while shell.outline.tree.is_empty() {
        frame(&mut view, &mut shell);
        shell.event(Event::Tick);
        assert!(Instant::now() < limit, "no symbols for the outline");
        std::thread::yield_now();
    }
    frame(&mut view, &mut shell);
    shot(&view, "outline-symbols");
    shell.run(Command::Do(Action::ToggleOutline));
    shell.event(Event::Tick);
    chord(&mut shell, Key::Enter, false, false);
    let editor = shell.workspace.active_editor().unwrap();
    assert_eq!(editor.cursor(), editor.buffer().text().find("main").unwrap());
    frame(&mut view, &mut shell);
    shot(&view, "brackets");

    let text = |shell: &Shell| {
        shell.workspace.active_editor().unwrap().buffer().text().to_owned()
    };
    shell.run(Command::Do(Action::Format));
    shell.event(Event::Tick);
    assert!(text(&shell).contains("// formatted\nfn main"));

    shell.run(Command::Do(Action::Undo));
    shell.run(Command::Do(Action::Rename));
    shell.event(Event::Tick);
    frame(&mut view, &mut shell);
    assert!(shell.picker_open());
    shot(&view, "rename");
    for _ in 0..4 {
        chord(&mut shell, Key::Backspace, false, false);
    }
    for typed in "start".chars() {
        shell.event(Event::Text(typed));
    }
    chord(&mut shell, Key::Enter, false, false);
    shell.event(Event::Tick);
    assert!(text(&shell).contains("fn start()"));

    shell.run(Command::Do(Action::ToggleCodeActions));
    shell.event(Event::Tick);
    frame(&mut view, &mut shell);
    shot(&view, "actions");
    chord(&mut shell, Key::Enter, false, false);
    assert!(text(&shell).starts_with("// noted\n"));

    shell.run(Command::Do(Action::FindAllReferences));
    shell.event(Event::Tick);
    frame(&mut view, &mut shell);
    shot(&view, "references");
    assert!(shell.picker_open());
}

/// An entry of the Extensions page, installed or one from the registry.
fn extension(name: &str, installed: Option<(bool, bool)>) -> crate::ui::extensions_binding::Entry {
    use crate::ui::extensions_binding as page;
    page::Entry {
        id: format!("test.{}", name.to_lowercase()),
        name: name.into(),
        publisher: "Loog".into(),
        version: "1.0.0".into(),
        tagline: format!("{name} support for the editor"),
        updated: String::new(),
        icon: "extension",
        icon_image: None,
        tint: 0,
        categories: vec!["Languages".into()],
        readme: vec![
            page::Block::Heading("Features".into()),
            page::Block::Bullets(vec!["Highlighting".into(), "Completion".into()]),
        ],
        readme_document: None,
        contributions: vec![page::Contribution::Table(page::Table {
            icon: "command",
            title: "Commands",
            total: 1,
            head: ["Name", "Title", "Key"],
            mono: [true, false, false],
            rows: vec![["test.run".into(), "Run | debug".into(), String::new()]],
            more: 0,
        })],
        changelog: Vec::new(),
        changelog_document: None,
        installed: installed.map(|(enabled, failed)| page::Installed {
            enabled,
            bundled: false,
            pinned: false,
            previous: None,
            location: "C:/extensions".into(),
            update: None,
            error: failed.then(|| page::Notice {
                title: "Could not start".into(),
                body: "The component is missing".into(),
            }),
            warning: None,
        }),
    }
}

#[test]
fn extensions_are_listed_searched_and_described() {
    use crate::ui::extensions_binding::{DetailTab, Frame};
    use extensions_page::ExtensionHit;

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_extensions();
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    shell.pages.extensions.frame = Some(Frame {
        installed: vec![
            extension("Rust", Some((true, false))),
            extension("Markdown", Some((false, false))),
            extension("Broken", Some((true, true))),
        ],
        available: vec![extension("Python", None)],
        ..Frame::default()
    });
    frame(&mut view, &mut shell);
    // What could not start comes first and is selected; the registry is not listed.
    assert_eq!(shell.pages.extensions.listed, ["test.broken", "test.markdown", "test.rust"]);
    assert_eq!(shell.pages.extensions.selected.as_deref(), Some("test.broken"));
    shot(&view, "extensions");

    let row = Hit::Extensions(pane, ExtensionHit::Row(2));
    click(&mut shell, row);
    frame(&mut view, &mut shell);
    assert_eq!(shell.pages.extensions.selected.as_deref(), Some("test.rust"));
    click(&mut shell, Hit::Extensions(pane, ExtensionHit::Tab(DetailTab::Contributions)));
    frame(&mut view, &mut shell);
    shot(&view, "extensions-contents");

    // Typing narrows the list and reaches the registry.
    for c in "python".chars() {
        shell.typed(c);
    }
    frame(&mut view, &mut shell);
    assert_eq!(shell.pages.extensions.listed, ["test.python"]);
    assert!(shell.hits.rect_of(&Hit::Extensions(pane, ExtensionHit::Row(0))).is_some());
    frame(&mut view, &mut shell);
    assert_eq!(shell.pages.extensions.selected.as_deref(), Some("test.python"));
    shot(&view, "extensions-search");
    chord(&mut shell, Key::Escape, false, false);
    frame(&mut view, &mut shell);
    assert_eq!(shell.pages.extensions.listed.len(), 3);
}

#[test]
fn markdown_is_read_and_pictures_are_shown() {
    let folder = Folder::new("preview");
    let notes = folder.0.join("readme.md");
    std::fs::write(
        &notes,
        "# 预览\n\nSome **strong** text with `code` and a [link](https://example.com).\n\n\
         - one\n- [x] two\n\n> quoted\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n".to_owned()
            + &"\nmore\n".repeat(80),
    )
    .unwrap();
    let picture = folder.0.join("dot.png");
    image::RgbaImage::from_pixel(120, 80, image::Rgba([40, 160, 220, 255]))
        .save(&picture)
        .unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(notes.clone(), OpenMode::Permanent);
    shell.run(Command::Do(Action::ToggleMarkdown));
    frame(&mut view, &mut shell);
    shot(&view, "markdown");
    let pane = shell.workspace.active_pane();
    let tab = shell.workspace.active().unwrap();
    let place = super::preview::Place::View(tab);
    let area = shell.hits.rect_of(&Hit::Reading(place)).expect("the file is read");
    // Typing does not reach the file while it is being read.
    shell.event(Event::Text('x'));
    let file = shell.workspace.pane_document(pane).unwrap();
    assert!(!shell.workspace.core.documents[&file].is_dirty());
    // Its words are selected and copied, by the keys and by dragging.
    shell.run(Command::Do(Action::SelectAll));
    let all = loog_render::App::copy(&mut shell, false).expect("all of it");
    assert!(all.contains("Some strong text with code and a link.") && all.contains("fn main() {}"), "{all}");
    let (x, y) = (area.x + area.w * 0.5 - 380.0, area.y + 30.0);
    shell.event(Event::PointerDown { x, y, button: Button::Primary, mods: Modifiers::default(), clicks: 1 });
    shell.event(Event::PointerMove { x: x + 700.0, y: y + 70.0 });
    shell.event(Event::PointerUp { x: x + 700.0, y: y + 70.0, button: Button::Primary });
    frame(&mut view, &mut shell);
    shot(&view, "markdown-selected");
    let taken = loog_render::App::copy(&mut shell, false).expect("what was dragged over");
    assert!(taken.len() > 10 && taken.len() < all.len(), "{taken}");
    // A code block copies itself.
    let (button, node) = shell.preview.readings[&place].copies()[0];
    let (x, y) = button.center();
    shell.event(Event::PointerDown { x, y, button: Button::Primary, mods: Modifiers::default(), clicks: 1 });
    shell.event(Event::PointerUp { x, y, button: Button::Primary });
    assert_eq!(shell.copied.take().as_deref(), Some("fn main() {}\n"), "{node:?}");
    shell.run(Command::Do(Action::ToggleMarkdown));
    frame(&mut view, &mut shell);
    assert!(shell.hits.rect_of(&Hit::Code(pane)).is_some());
    // A preview beside the file leaves the file's own tab as it was.
    shell.run(Command::Do(Action::MarkdownPreviewToSide));
    frame(&mut view, &mut shell);
    assert!(shell.reading() && shell.reading_view(pane).is_none());
    assert!(shell.hits.rect_of(&Hit::Code(pane)).is_some());
    shot(&view, "markdown-beside");
    let beside = shell.workspace.active_pane();
    // The two scroll together, whichever is moved.
    let read = super::preview::Place::View(shell.workspace.active().unwrap());
    shell.workspace.core.set_scroll(pane, 0.0, 600.0);
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    let reader = shell.workspace.view(shell.workspace.active().unwrap()).unwrap().reader;
    assert!(reader.source_byte > 100, "the preview followed the source: {reader:?}");
    shell.reading_wheel(read, 0.0, 0.0, 0.0, -100.0);
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert_eq!(shell.workspace.scroll(pane).1, 0.0, "the source followed the preview");
    shell.run(Command::Do(Action::ToggleMarkdown));
    shell.workspace.core.activate_pane(pane);
    frame(&mut view, &mut shell);
    assert!(shell.reading_view(beside).is_none());

    shell.open_path(picture, OpenMode::Permanent);
    frame(&mut view, &mut shell);
    shot(&view, "picture");
    assert!(shell.hits.rect_of(&Hit::Preview(pane)).is_some());
}

#[test]
fn every_match_in_the_folder_is_replaced_and_files_are_copied_and_moved() {
    let folder = Folder::new("replace");
    std::fs::write(folder.0.join("other.txt"), "one more one\r\n").unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    // One of the files with the word is open: it is edited, not written.
    shell.open_path(folder.0.join("notes.txt"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Char('F'), true, true);
    for c in "one".chars() {
        shell.event(Event::Text(c));
    }
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while !shell.search.results().complete {
        shell.event(Event::Woken);
        assert!(Instant::now() < limit, "the search did not finish");
        std::thread::yield_now();
    }
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::SearchTool(search_panel::SearchTool::Replace));
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::SearchReplaceField);
    for c in "1".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    shot(&view, "replace");
    click(&mut shell, Hit::SearchReplaceAll);
    assert!(shell.dialog.is_some());
    shell.run(Command::ReplaceEverywhere);
    assert_eq!(std::fs::read(folder.0.join("other.txt")).unwrap(), b"1 more 1\r\n");
    assert_eq!(std::fs::read(folder.0.join("notes.txt")).unwrap(), b"one\ntwo\n");
    assert_eq!(shell.workspace.active_editor().unwrap().buffer().text(), "1\ntwo\n");

    shell.run(Command::Clip(folder.0.join("src"), false));
    shell.run(Command::PasteInto(folder.0.clone()));
    assert!(folder.0.join("src 2/main.rs").is_file());
    shell.run(Command::Clip(folder.0.join("other.txt"), true));
    shell.run(Command::PasteInto(folder.0.join("src 2")));
    assert!(folder.0.join("src 2/other.txt").is_file());
    assert!(!folder.0.join("other.txt").exists());
}

#[test]
fn settings_are_changed_on_their_page_and_take_effect() {
    use settings_page::SettingsHit;
    let folder = Folder::new("settings");
    let file = folder.0.join("settings.json");
    let mut shell = shell();
    shell.settings_file = Some(file.clone());
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(folder.0.join("notes.txt"), OpenMode::Permanent);
    shell.run(Command::Do(Action::OpenSettings));
    frame(&mut view, &mut shell);
    shot(&view, "settings");
    let pane = shell.workspace.active_pane();
    let hit = |hit| Hit::Settings(pane, hit);
    let index = |key| {
        crate::features::settings::registry::defs().iter().position(|d| d.key == key).unwrap()
    };

    click(&mut shell, hit(SettingsHit::Area(crate::features::settings::registry::Area::Editor)));
    frame(&mut view, &mut shell);
    shot(&view, "settings-editor");

    // What is typed goes into the search, not into a document.
    for c in "tab width".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    let tab_width = index("editor.tab_width");
    click(&mut shell, hit(SettingsHit::Step(tab_width, true)));
    frame(&mut view, &mut shell);
    assert_eq!(shell.settings.editor.tab_width, 5);
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"tab_width\": 5"));
    click(&mut shell, hit(SettingsHit::Reset(tab_width)));
    frame(&mut view, &mut shell);
    assert_eq!(shell.settings.editor.tab_width, 4);

    shell.pages.settings.search.set("whitespace");
    frame(&mut view, &mut shell);
    click(&mut shell, hit(SettingsHit::Toggle(index("editor.show_whitespace"))));
    frame(&mut view, &mut shell);
    assert!(shell.code.whitespace);
    shot(&view, "settings-search");

    // A choice opens the library's list, and picking from it is saved.
    shell.pages.settings.search.set("line ending");
    frame(&mut view, &mut shell);
    click(&mut shell, hit(SettingsHit::Choose(index("editor.new_file_line_ending"))));
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "menu");
    let chosen = shell.hits.rect_of(&hit(SettingsHit::Choose(index("editor.new_file_line_ending")))).unwrap();
    // The second row of the list, which lies under the box.
    let (x, y) = (chosen.x + 20.0, chosen.y + chosen.h + 4.0 + 4.0 + 45.0);
    shell.event(Event::PointerMove { x, y });
    shell.event(Event::press(x, y));
    shell.event(Event::release(x, y));
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert_eq!(shell.settings.editor.new_file_line_ending.core(), loog_editor_core::text::LineEnding::Crlf);

    shell.pages.settings.search.set("");
    shell.pages.settings.area = None;
    frame(&mut view, &mut shell);
    shot(&view, "settings-recent");
}

#[test]
fn keys_are_searched_rebound_and_reset_on_the_keymap_page() {
    use keymap_page::KeymapHit;
    let folder = Folder::new("keymap");
    let file = folder.0.join("keymap.json");
    let mut shell = shell();
    shell.keymap_file = Some(file.clone());
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.run(Command::Do(Action::OpenKeymap));
    frame(&mut view, &mut shell);
    shot(&view, "keymap");
    let pane = shell.workspace.active_pane();
    let hit = |hit| Hit::Keymap(pane, hit);

    for c in "workspace.open_keymap_file".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    let (lines, shown) = shell.pages.keymap.shown();
    let line = shown[0];
    assert_eq!(lines[line].action, "workspace.open_keymap_file");

    // Every key pressed while a line is edited is recorded, then Enter keeps it.
    click(&mut shell, hit(KeymapHit::Row(line)));
    frame(&mut view, &mut shell);
    shell.keymap_click(KeymapHit::Edit(line), 1);
    let mods = Modifiers { ctrl: true, alt: true, shift: true, ..Modifiers::default() };
    shell.event(Event::Key { key: Key::F(9), mods });
    frame(&mut view, &mut shell);
    shot(&view, "keymap-editing");
    chord(&mut shell, Key::Enter, false, false);
    frame(&mut view, &mut shell);
    assert!(std::fs::read_to_string(&file).unwrap().contains("open_keymap_file"));
    let (lines, shown) = shell.pages.keymap.shown();
    assert!(!lines[shown[0]].keys.is_empty() && lines[shown[0]].resettable);

    // Looking a keystroke up finds what it does.
    click(&mut shell, hit(KeymapHit::Record));
    shell.pages.keymap.search.set("");
    shell.event(Event::Key { key: Key::F(9), mods });
    frame(&mut view, &mut shell);
    let (lines, shown) = shell.pages.keymap.shown();
    assert_eq!(shown.len(), 1);
    let line = shown[0];
    assert_eq!(lines[line].action, "workspace.open_keymap_file");
    chord(&mut shell, Key::Escape, false, false);

    shell.keymap_click(KeymapHit::Reset(line), 1);
    let (lines, _) = shell.pages.keymap.shown();
    assert!(lines.iter().filter(|l| l.action == "workspace.open_keymap_file").all(|l| !l.resettable));
}

#[test]
fn long_lines_wrap_blocks_fold_and_headers_stay() {
    let folder = Folder::new("layout");
    let file = folder.0.join("deep.rs");
    let body: String = (0..60).map(|n| format!("        step({n});\n")).collect();
    let long = "word ".repeat(60);
    let text = format!("// {long}\nfn outer() {{\n    if true {{\n{body}    }}\n}}\nfn after() {{}}\n");
    std::fs::write(&file, &text).unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(file, OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    let rows = |shell: &mut Shell| shell.display_map(pane).unwrap().len();
    let lines = text.lines().count() + 1;
    assert_eq!(rows(&mut shell), lines);

    // Wrapping gives the long line several rows, and Down stays inside it.
    shell.run(Command::Do(Action::ToggleSoftWrap));
    frame(&mut view, &mut shell);
    assert!(rows(&mut shell) > lines);
    chord(&mut shell, Key::Down, false, false);
    frame(&mut view, &mut shell);
    let editor = shell.workspace.active_editor().unwrap();
    assert_eq!(editor.line_col().0, 0);
    assert!(editor.cursor() > 0);
    shot(&view, "wrapped");
    shell.run(Command::Do(Action::ToggleSoftWrap));
    frame(&mut view, &mut shell);

    // Scrolled into the blocks, their headers stay at the top.
    shell.scroll_pane(pane, 0.0, shell.code.line_height * 20.0);
    frame(&mut view, &mut shell);
    let pinned: Vec<usize> = shell.pinned(pane).iter().map(|pin| pin.line).collect();
    assert_eq!(pinned, [1, 2]);
    shot(&view, "sticky");
    click(&mut shell, Hit::Pinned(pane, 2));
    frame(&mut view, &mut shell);
    assert_eq!(shell.workspace.active_editor().unwrap().line_col().0, 2);

    // The gutter closes a block; going into it opens it again.
    shell.scroll_pane(pane, 0.0, 0.0);
    frame(&mut view, &mut shell);
    let gutter = shell.hits.rect_of(&Hit::Gutter(pane)).unwrap();
    let (x, y) = (gutter.x + gutter.w - 4.0, gutter.y + shell.code.line_height * 1.5);
    shell.event(Event::press(x, y));
    shell.event(Event::release(x, y));
    frame(&mut view, &mut shell);
    assert!(rows(&mut shell) < 8, "{} rows", rows(&mut shell));
    shot(&view, "folded");
    // Down from the header passes over what is hidden.
    shell.run(Command::Do(Action::MoveDown));
    frame(&mut view, &mut shell);
    assert!(shell.workspace.active_editor().unwrap().line_col().0 > 60);
    // An edit above keeps the fold closed.
    shell.run(Command::Do(Action::MoveToBeginning));
    shell.run(Command::Do(Action::Newline));
    frame(&mut view, &mut shell);
    assert!(rows(&mut shell) < 9);
    shell.run(Command::Do(Action::UnfoldAll));
    frame(&mut view, &mut shell);
    assert_eq!(rows(&mut shell), lines + 1);
    shell.run(Command::Do(Action::FoldAll));
    frame(&mut view, &mut shell);
    assert!(rows(&mut shell) < 8);
}

#[test]
fn a_package_theme_is_previewed_chosen_and_saved() {
    use crate::features::settings::theme_id::{ThemeId, REGISTRY_TURN};
    use crate::ui::{theme, theme_package};

    let _turn = REGISTRY_TURN.lock().unwrap_or_else(|e| e.into_inner());
    // A theme file of the caller's, to look at, or a small one of our own.
    let source = std::env::var("LOOG_UI_THEME")
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_else(|| {
            r##"{ "name": "Paper", "colors": { "bg": "#f7f7f8", "sidebar": "#eff0f3" } }"##.to_owned()
        });
    let parsed = theme_package::parse(&source).unwrap();
    theme::set_package_themes(vec![("test.ui.paper".into(), parsed.name, parsed.palette)]);
    let paper = ThemeId::parse("test.ui.paper").unwrap();

    let folder = Folder::new("theme");
    let settings = folder.0.join("settings.json");
    let mut shell = shell();
    shell.settings_file = Some(settings.clone());
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.join("src/main.rs"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let corner = |view: &Offscreen| view.pixels().unwrap()[..4].to_vec();
    let dark = corner(&view);

    // Looking at a theme in the list shows it; leaving takes it back. The open
    // list is drawn without the redraw check: its rounded edge can differ from a
    // full redraw by one step of one channel.
    shell.run(Command::Do(Action::SelectTheme));
    view.frame(&mut shell, 0.0).unwrap();
    let listed = corner(&view);
    chord(&mut shell, Key::Down, false, false);
    view.frame(&mut shell, 0.0).unwrap();
    assert_ne!(corner(&view), listed);
    chord(&mut shell, Key::Escape, false, false);
    view.frame(&mut shell, 0.0).unwrap();
    assert_eq!(shell.settings.theme, ThemeId::default());
    assert_eq!(corner(&view), dark);

    shell.run(Command::Do(Action::SelectTheme));
    view.frame(&mut shell, 0.0).unwrap();
    chord(&mut shell, Key::Down, false, false);
    chord(&mut shell, Key::Enter, false, false);
    frame(&mut view, &mut shell);
    assert_eq!(shell.settings.theme, paper);
    assert_ne!(corner(&view), dark);
    assert!(std::fs::read_to_string(&settings).unwrap().contains("test.ui.paper"));
    shot(&view, "themed");
    view.verify().map(|changed| assert_eq!(changed, 0)).unwrap();
    theme::set_package_themes(Vec::new());
}

#[test]
fn a_list_an_extension_opens_is_shown_and_followed() {
    use crate::app::palette::{Asked, FilePick};
    use loog_extension_host::{
        PaletteActivity, PaletteChoice, PaletteCommand, PaletteMode, PaletteView,
    };

    fn asked(command: PaletteCommand) -> Vec<Asked> {
        vec![Asked { owner: "test.rust".into(), generation: 1, command }]
    }
    fn view_of(mode: PaletteMode, choices: Vec<PaletteChoice>) -> PaletteView {
        PaletteView {
            tags: vec!["Connect".into()],
            placeholder: "Pick a host".into(),
            mode,
            choices,
            activity: PaletteActivity::Idle,
            note: Some("Listing hosts".into()),
            text: None,
            selected: None,
        }
    }
    fn choice(title: &str, group: &str) -> PaletteChoice {
        PaletteChoice {
            id: title.to_lowercase(),
            title: title.into(),
            detail: Some("10.0.0.1".into()),
            group: Some(group.into()),
            trailing: Some("ssh".into()),
            depth: 0,
            expanded: None,
            icon: None,
            action: Some("Forget".into()),
            dim: false,
        }
    }

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    let choices = vec![choice("Alpha", "Saved"), choice("Beta", "Recent"), choice("Gamma", "Saved")];
    let open = PaletteCommand::Open { session: 7, view: view_of(PaletteMode::Choose, choices) };
    shell.take_palette_requests(asked(open), Vec::new());
    frame(&mut view, &mut shell);
    let list = shell.palette.as_ref().unwrap();
    let titles: Vec<_> = list.items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["Alpha", "Gamma", "Beta"], "a group stands together");
    shot(&view, "extension-list");

    // Answering leaves the list up until the extension says what comes next.
    shell.answer_session(Some(1), loog_extension_host::PaletteTrigger::Click);
    assert!(shell.palette.is_some());

    let update = PaletteCommand::Update { session: 7, view: view_of(PaletteMode::Secret, Vec::new()) };
    shell.take_palette_requests(asked(update), Vec::new());
    for c in "secret".chars() {
        shell.typed(c);
    }
    frame(&mut view, &mut shell);
    assert!(shell.palette.as_ref().unwrap().field.masked);
    shot(&view, "extension-secret");

    // A file is asked for with the system dialog.
    let pick = FilePick { owner: "test.rust".into(), generation: 1, request: 3, title: "Key".into() };
    shell.take_palette_requests(asked(PaletteCommand::Close { session: 7 }), vec![pick]);
    assert!(shell.palette.is_none());
    assert!(matches!(shell.requests.last(), Some(Request::PickPaths { .. })));
}

#[test]
fn views_an_extension_shows_are_laid_out_and_answer_the_pointer() {
    use crate::features::extensions::ui::{
        Attachment, ButtonRole, CheckState, Control, ControlRole, FlatNode, Kind, Listing, Model,
        Properties, Relation, Style, Windowed,
    };

    fn node(id: u64, parent: Option<u64>, kind: Kind, text: &str) -> FlatNode {
        FlatNode {
            node: id,
            parent,
            attachment: Attachment::Detached,
            properties: Properties {
                id: format!("n{id}").into(),
                kind,
                text: (!text.is_empty()).then(|| text.to_owned()),
                icon: None,
                foreground: None,
                background: None,
                width: None,
                height: None,
                padding: 0.0,
                gap: 0.0,
                visible: true,
                label: None,
                cursor: None,
                style: Style::default(),
                control: None,
                component: None,
                list: Listing::default(),
            },
            motion: Default::default(),
        }
    }
    fn at(mut node: FlatNode, target: &str) -> FlatNode {
        node.attachment =
            Attachment::Relative { target: target.into(), relation: Relation::Append, order: 0 };
        node
    }
    fn control(mut node: FlatNode, role: ControlRole) -> FlatNode {
        node.properties.control = Some(Control { role, enabled: true });
        node
    }

    let mut panel = at(node(2, None, Kind::Column, ""), "window.overlays");
    panel.properties.width = Some(360.0);
    panel.properties.padding = 12.0;
    panel.properties.gap = 8.0;
    let mut list = node(8, Some(2), Kind::Block, "");
    list.properties.height = Some(66.0);
    list.properties.list.windowed = Some(Windowed { count: 20, row_height: 22.0, selected: Some(1) });
    let row = |id: u64, index: u32, text: &str| {
        let mut row = node(id, Some(8), Kind::Text, text);
        row.properties.list.row = Some(index);
        row
    };
    let buttons = node(4, Some(2), Kind::Row, "");
    let mut run = control(node(5, Some(4), Kind::Button, "Run"), ControlRole::Button(ButtonRole::Primary));
    run.properties.label = Some("Run".into());
    let mut field = node(7, Some(2), Kind::TextInput, "");
    field.properties.label = Some("Filter".into());
    let nodes = vec![
        at(node(1, None, Kind::Text, "3 tasks"), "statusbar.right"),
        panel,
        node(3, Some(2), Kind::Text, "Tasks"),
        buttons,
        run,
        control(node(6, Some(4), Kind::Block, ""), ControlRole::Switch(true)),
        control(node(12, Some(4), Kind::Block, ""), ControlRole::Checkbox(CheckState::On)),
        control(node(13, Some(2), Kind::Block, ""), ControlRole::Progress(0.6)),
        field,
        list,
        row(9, 0, "build"),
        row(10, 1, "test"),
        row(11, 2, "lint"),
    ];
    let mut model = Model::default();
    model.begin_session(1);
    model.replace(1, "test.tasks".into(), 1, nodes);

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.widgets.roots = model.roots();
    frame(&mut view, &mut shell);
    shot(&view, "extension-views");

    // Every part that answers is found by the pointer.
    let spots: Vec<_> = (0..40).filter_map(|i| shell.hits.rect_of(&Hit::Widget(i))).collect();
    assert!(spots.len() > 6, "{} parts", spots.len());
}

/// Opens a table with the preview extensions of `LOOG_TEST_PREVIEWS` and waits
/// for their process to draw it.
#[test]
fn an_installed_preview_draws_its_file() {
    let Some(installed) = std::env::var_os("LOOG_TEST_PREVIEWS") else { return };
    let root = std::env::temp_dir().join(format!("loog-preview-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let table = root.join("table.csv");
    std::fs::write(&table, "name,size\nalpha,1\nbeta,2\n").unwrap();

    let mut shell = shell();
    shell.language.services =
        Some(crate::ui::services::Services::hosting(Path::new(&installed), &root));
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(table.clone(), OpenMode::Permanent);
    let file = shell.workspace.active_document().unwrap();
    assert!(shell.workspace.core.documents[&file].preview.is_some(), "no extension claimed it");

    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        shell.serve();
        view.frame(&mut shell, 0.0).unwrap();
        if shell.surfaces.drawn(file) {
            break;
        }
        assert!(std::time::Instant::now() < limit, "no frame: {:?}", shell.surfaces.error(file));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    frame(&mut view, &mut shell);
    shot(&view, "preview-surface");

    shell.run(Command::Do(crate::features::keys::actions::Action::ToggleSource));
    let document = &shell.workspace.core.documents[&file];
    assert!(document.preview.is_none());
    assert!(document.buffer.text().starts_with("name"));
    drop(shell);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn another_display_language_is_chosen_from_an_installed_pack() {
    use crate::features::localization::{self, Locale};
    // Text only this test reads: the language is global to the process.
    let messages = localization::parse(r#"{"Display language": "显示语言"}"#).unwrap();
    let (tag, label) = ("zh-CN".to_owned(), "简体中文".to_owned());
    localization::set_available(vec![Locale { tag, label, messages }]);
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    assert_eq!(localization::tr("Display language"), "Display language");

    shell.run(Command::Do(Action::SelectDisplayLanguage));
    frame(&mut view, &mut shell);
    shot(&view, "languages");
    chord(&mut shell, Key::Down, false, false);
    chord(&mut shell, Key::Enter, false, false);
    assert_eq!(shell.settings.ui_language.as_deref(), Some("zh-CN"));
    assert_eq!(localization::tr("Display language"), "显示语言");

    shell.choose_language(None);
    assert_eq!(localization::tr("Display language"), "Display language");
    localization::set_available(Vec::new());
}

#[test]
fn what_was_opened_is_offered_again_and_can_be_taken_off() {
    let folder = Folder::new("recent");
    let session = folder.0.join("workspace.json");
    let mut earlier = shell();
    earlier.recents = crate::ui::recents::Recents::load(session.clone());
    earlier.open_path(folder.0.join("src"), OpenMode::Permanent);

    let mut shell = shell();
    shell.recents = crate::ui::recents::Recents::load(session.clone());
    let mut view = Offscreen::new(WIDTH, 800, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shot(&view, "welcome-recent");
    click(&mut shell, Hit::Recent(0));
    assert_eq!(shell.explorer.root().and_then(|r| r.file_name()), Some("src".as_ref()));
    // The open folder stays in the list.
    frame(&mut view, &mut shell);
    assert!(shell.hits.rect_of(&Hit::Recent(0)).is_some());
    assert!(shell.hits.rect_of(&Hit::RecentForget(0)).is_none());

    let mut other = self::shell();
    other.recents = crate::ui::recents::Recents::load(session.clone());
    frame(&mut view, &mut other);
    let row = other.hits.rect_of(&Hit::Recent(0)).unwrap();
    other.event(Event::PointerMove { x: row.x + 8.0, y: row.y + 8.0 });
    frame(&mut view, &mut other);
    click(&mut other, Hit::RecentForget(0));
    assert!(crate::ui::recents::Recents::load(session).list.is_empty());
}

#[test]
fn a_repository_is_cloned_and_opened() {
    let folder = Folder::new("clone-from");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    let into = Folder::new("clone-into");

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::CloneRow);
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Enter, false, false);
    assert!(shell.prompt.as_ref().is_some_and(|p| p.error.is_some()), "an empty address is refused");
    for c in folder.0.display().to_string().chars() {
        shell.event(Event::Text(c));
    }
    chord(&mut shell, Key::Enter, false, false);
    shell.paths(CLONE_INTO, vec![into.0.clone()]);
    assert!(shell.prompt.is_none() && shell.dialog.is_none());
    let target = into.0.join(folder.0.file_name().unwrap());
    let limit = Instant::now() + std::time::Duration::from_secs(30);
    while shell.explorer.root() != Some(target.as_path()) {
        shell.event(Event::Woken);
        assert!(shell.dialog.is_none(), "{:?}", shell.dialog.as_ref().map(|d| &d.message));
        assert!(Instant::now() < limit, "the clone did not end");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(target.join("notes.txt").is_file());
}

#[test]
fn the_window_comes_back_as_it_was_left() {
    let folder = Folder::new("session");
    let file = folder.0.join("workspace.json");
    std::fs::write(&file, r#"{"recent_settings":["kept"]}"#).unwrap();
    let main = folder.0.join("src").join("main.rs");
    std::fs::write(&main, "fn main() {\n    one();\n}\n").unwrap();
    let other = folder.0.join("other.txt");
    std::fs::write(&other, "other\n").unwrap();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();

    let mut first = shell();
    first.keep_session(file.clone(), None);
    first.open_path(folder.0.clone(), OpenMode::Permanent);
    first.open_path(other.clone(), OpenMode::Permanent);
    first.open_path(main.clone(), OpenMode::Permanent);
    frame(&mut view, &mut first);
    chord(&mut first, Key::Char('\\'), true, false);
    frame(&mut view, &mut first);
    let pane = first.workspace.active_pane();
    first.toggle_fold(pane, 0);
    first.new_terminal();
    frame(&mut view, &mut first);
    let tabs = |shell: &Shell| -> Vec<usize> {
        let panes = shell.workspace.pane_ids();
        panes.iter().map(|&pane| shell.workspace.pane(pane).unwrap().items().len()).collect()
    };
    let left = tabs(&first);
    assert!(first.close());

    let mut second = shell();
    second.keep_session(file.clone(), None);
    frame(&mut view, &mut second);
    assert_eq!(second.explorer.root(), first.explorer.root());
    assert_eq!(tabs(&second), left);
    assert_eq!(second.workspace.pane_count(), 2);
    assert_eq!(second.workspace.active_path(), first.workspace.active_path());
    let view_id = second.workspace.active().unwrap();
    assert_eq!(second.saved_folds(view_id).len(), 1);
    assert_eq!(second.terminals.model.tabs().len(), 1);
    assert!(second.terminals.open);
    assert!(std::fs::read_to_string(&file).unwrap().contains("kept"));
    shot(&view, "restored");
    second.terminals.shutdown();

    // Naming another folder at the start leaves the saved tabs out.
    let mut third = shell();
    third.keep_session(file, Some(&folder.0.join("src")));
    assert!(third.explorer.root().is_none());
    assert!(third.terminals.model.is_empty());
}

#[test]
fn the_gear_menu_opens_above_the_gear() {
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Manage);
    frame(&mut view, &mut shell);
    let popup = shell.popup.as_ref().unwrap();
    let area = popup.area((WIDTH as f32, HEIGHT as f32));
    assert!(area.y > 0.0 && area.y + area.h <= HEIGHT as f32 - STATUS_H);
    shot(&view, "gear-menu");
}

#[test]
fn menus_open_from_the_title_the_path_the_status_bar_and_by_right_click() {
    let folder = Folder::new("menus");
    let main = folder.0.join("src").join("main.rs");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.open_path(main.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    // Each part opens a list, which is drawn and then closed.
    let mut view2 = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    let mut open = |shell: &mut Shell, name: &str| {
        for _ in 0..30 {
            frame(&mut view, shell);
        }
        shot(&view, name);
        chord(shell, Key::Escape, false, false);
        frame(&mut view, shell);
        assert!(shell.popup.is_none());
    };
    click(&mut shell, Hit::Menu);
    open(&mut shell, "menu-project");
    click(&mut shell, Hit::Status(StatusPart::LineEnding));
    assert_eq!(shell.popup.as_ref().unwrap().rows.len(), 2);
    frame(&mut view2, &mut shell);
    click(&mut shell, Hit::MenuRow(1));
    assert_eq!(shell.workspace.active_editor().unwrap().line_ending(), "\r\n");
    open(&mut shell, "menu-after-ending");
    click(&mut shell, Hit::Status(StatusPart::Indent));
    frame(&mut view2, &mut shell);
    click(&mut shell, Hit::MenuRow(0));
    let settings = shell.editor_settings(shell.workspace.active_pane());
    assert_eq!((settings.use_tabs, settings.indent_size), (false, 2));
    open(&mut shell, "menu-after-indent");
    click(&mut shell, Hit::Status(StatusPart::Indent));
    open(&mut shell, "menu-indent");
    click(&mut shell, Hit::Status(StatusPart::Encoding));
    assert!(shell.popup.as_ref().unwrap().rows.len() > 2);
    open(&mut shell, "menu-encoding");
    // The path: the folder lists what is in it, and a folder in a list opens beside.
    click(&mut shell, Hit::Path(1));
    open(&mut shell, "menu-path");
    click(&mut shell, Hit::Path(1));
    chord(&mut shell, Key::Down, false, false);
    chord(&mut shell, Key::Enter, false, false);
    assert!(shell.popup.is_none(), "a file of the list opens");
    shell.tree_menu(60.0, 80.0, Some(0));
    open(&mut shell, "menu-tree");
    let pane = shell.workspace.active_pane();
    let tab = shell.workspace.active().unwrap();
    shell.tab_menu(330.0, 46.0, pane, tab);
    assert!(shell.popup.as_ref().unwrap().rows.len() >= 14);
    open(&mut shell, "menu-tab");
    shell.tree_menu(60.0, 80.0, Some(1));
    open(&mut shell, "menu-tree-file");
    shell.editor_menu(500.0, 100.0);
    open(&mut shell, "menu-editor");
    click(&mut shell, Hit::Status(StatusPart::Language));
    for _ in 0..30 {
        frame(&mut view, &mut shell);
    }
    shot(&view, "menu-highlighting");
    chord(&mut shell, Key::Escape, false, false);
    assert!(!shell.covered());
}

#[test]
fn a_folder_is_added_to_the_window_and_taken_out_again() {
    let (folder, other) = (Folder::new("workspace-a"), Folder::new("workspace-b"));
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    let alone = shell.explorer.rows.len();
    shell.add_folder(other.0.clone());
    frame(&mut view, &mut shell);
    assert_eq!(shell.explorer.roots().len(), 2);
    assert_eq!(shell.explorer.rows.len(), 2 * (alone + 1));
    shell.tree_menu(60.0, 80.0, Some(0));
    for _ in 0..30 {
        frame(&mut view, &mut shell);
    }
    shot(&view, "menu-workspace");
    shell.run(Command::RemoveFolder(folder.0.clone()));
    frame(&mut view, &mut shell);
    assert_eq!(shell.explorer.root(), Some(other.0.as_path()));
    assert_eq!(shell.explorer.rows.len(), alone);
    shell.run(Command::RemoveFolder(other.0.clone()));
    frame(&mut view, &mut shell);
    assert!(shell.explorer.root().is_none());
}

#[test]
fn the_maximize_button_is_named_to_the_system() {
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    let r = shell.hits.rect_of(&Hit::Maximize).unwrap();
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    assert!(shell.maximize_button(x, y));
    assert!(!shell.maximize_button(x - r.w, y));
    assert!(!shell.caption(x, y));
}

#[test]
fn the_palette_is_driven_as_it_was_before() {
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    let open = |shell: &mut Shell| chord(shell, Key::Char('P'), true, true);
    open(&mut shell);
    let count = shell.palette.as_ref().unwrap().shown.len();
    assert_eq!(shell.palette.as_ref().unwrap().header(0), Some("Workspace"));
    // Ctrl+N and Ctrl+P step; a step off the first row wraps to the last.
    chord(&mut shell, Key::Char('N'), true, false);
    assert_eq!(shell.palette.as_ref().unwrap().selected, 1);
    chord(&mut shell, Key::Char('P'), true, false);
    chord(&mut shell, Key::Up, false, false);
    let list = shell.palette.as_ref().unwrap();
    assert_eq!(list.selected, count - 1);
    assert_eq!(list.top + list.rows_from(list.top), count);
    // A page stops at the end.
    chord(&mut shell, Key::PageDown, false, false);
    assert_eq!(shell.palette.as_ref().unwrap().selected, count - 1);
    // The shortcut that opens the list closes it.
    open(&mut shell);
    assert!(shell.palette.is_none());

    // Resting the pointer on a row chooses it.
    open(&mut shell);
    frame(&mut view, &mut shell);
    let row = shell.hits.rect_of(&Hit::PaletteRow(2)).unwrap();
    shell.event(Event::PointerMove { x: row.x + 40.0, y: row.y + row.h * 0.5 });
    assert_eq!(shell.palette.as_ref().unwrap().selected, 2);

    // What was run is listed first, under its own name.
    for c in "toggle drawer".chars() {
        shell.event(Event::Text(c));
    }
    assert!(!shell.palette.as_ref().unwrap().matched[0].is_empty());
    chord(&mut shell, Key::Enter, false, false);
    open(&mut shell);
    let list = shell.palette.as_ref().unwrap();
    assert_eq!(list.header(0), Some("Recent"));
    assert_eq!(list.items[list.shown[0]].title, "Toggle Drawer");
    for _ in 0..30 {
        frame(&mut view, &mut shell);
    }
    shot(&view, "palette-recent");

    for c in "zzzzqq".chars() {
        shell.event(Event::Text(c));
    }
    assert!(shell.palette.as_ref().unwrap().shown.is_empty());
    for _ in 0..30 {
        frame(&mut view, &mut shell);
    }
    shot(&view, "palette-none");
    chord(&mut shell, Key::Escape, false, false);
    assert!(shell.palette.is_none());
}

#[test]
fn the_search_section_works_as_it_did_before() {
    use search_panel::SearchTool;
    let folder = Folder::new("search");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    fn settle(view: &mut Offscreen, shell: &mut Shell) {
        let limit = Instant::now() + std::time::Duration::from_secs(10);
        frame(view, shell);
        while shell.search.model.status().running {
            shell.event(Event::Woken);
            assert!(Instant::now() < limit, "the search did not finish");
            std::thread::yield_now();
        }
        for _ in 0..30 {
            frame(view, shell);
        }
    }
    chord(&mut shell, Key::Char('F'), true, true);
    for c in "answer".chars() {
        shell.event(Event::Text(c));
    }
    settle(&mut view, &mut shell);
    shot(&view, "search-found");
    assert_eq!(shell.search.results().matches, 2);
    let rows = shell.search.rows.len();

    // Down leaves the query for the first match and shows it.
    chord(&mut shell, Key::Down, false, false);
    assert_eq!(shell.focus, Focus::Results);
    assert!(shell.search.chosen().is_some());
    chord(&mut shell, Key::Down, false, false);
    assert_eq!(shell.search.selected.as_ref().map(|(_, at)| *at), Some(1));
    settle(&mut view, &mut shell);

    // A file folds, and all of them at once.
    click(&mut shell, Hit::SearchRow(0));
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert_eq!(shell.search.rows.len(), 1, "shut once the fold has arrived");
    click(&mut shell, Hit::SearchTool(SearchTool::CollapseAll));
    assert_eq!(shell.search.rows.len(), rows);

    // Replace and the filters open under the query.
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::SearchTool(SearchTool::Replace));
    assert_eq!(shell.focus, Focus::SearchReplace);
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::SearchTool(SearchTool::Filters));
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::SearchTool(SearchTool::Exclude));
    for c in "*.rs".chars() {
        shell.event(Event::Text(c));
    }
    settle(&mut view, &mut shell);
    assert_eq!(shell.search.results().matches, 0);
    shot(&view, "search-filtered");
    click(&mut shell, Hit::SearchTool(SearchTool::ResetFilters));
    settle(&mut view, &mut shell);
    assert_eq!(shell.search.results().matches, 2);

    // Alt+C matches case.
    shell.focus = Focus::Query;
    shell.event(Event::Key {
        key: Key::Char('C'),
        mods: Modifiers { alt: true, ..Default::default() },
    });
    assert!(shell.search.options.case_sensitive);
    settle(&mut view, &mut shell);
    click(&mut shell, Hit::SearchTool(SearchTool::Filters));
    assert!(!shell.search.filters_open);
    chord(&mut shell, Key::Down, false, false);
    settle(&mut view, &mut shell);
    shot(&view, "search-chosen");

    click(&mut shell, Hit::SearchTool(SearchTool::Clear));
    assert!(shell.search.query.text().is_empty() && shell.search.rows.is_empty());
}

#[test]
fn scrollbars_show_under_the_pointer_and_are_dragged() {
    let folder = Folder::new("bars");
    let text: String = (0..400).map(|line| format!("line {line}\n")).collect();
    std::fs::write(folder.0.join("long.txt"), text).unwrap();
    for file in 0..60 {
        std::fs::write(folder.0.join(format!("file-{file:02}.txt")), "").unwrap();
    }
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.open_path(folder.0.join("long.txt"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    let code = shell.hits.rect_of(&Hit::Code(pane)).unwrap();
    let away = view.pixels().unwrap();

    // The bar comes as the pointer comes over the view.
    let x = code.x + code.w - 5.0;
    assert!(shell.event(Event::PointerMove { x, y: code.y + 8.0 }));
    frame(&mut view, &mut shell);
    assert!(away != view.pixels().unwrap(), "no bar under the pointer");
    shot(&view, "bar-code");

    // Its thumb is dragged, and the text under it follows.
    shell.event(Event::press(x, code.y + 8.0));
    frame(&mut view, &mut shell);
    assert!(shell.event(Event::PointerMove { x, y: code.y + 200.0 }));
    frame(&mut view, &mut shell);
    let dragged = shell.workspace.scroll(pane).1;
    assert!(dragged > 1000.0, "{dragged}");
    shell.event(Event::release(x, code.y + 200.0));
    frame(&mut view, &mut shell);

    // The file tree has one too.
    let tree = shell.hits.rect_of(&Hit::TreeArea).unwrap();
    let x = tree.x + tree.w - 6.0;
    shell.event(Event::PointerMove { x, y: tree.y + 40.0 });
    frame(&mut view, &mut shell);
    shot(&view, "bar-tree");
    shell.event(Event::press(x, tree.y + 300.0));
    frame(&mut view, &mut shell);
    shell.event(Event::release(x, tree.y + 300.0));
    assert!(shell.explorer.scroll > 0.0);
}

#[test]
fn a_drag_lights_up_nothing_it_passes() {
    let folder = Folder::new("held");
    let text: String = (0..200).map(|line| format!("line {line}\n")).collect();
    std::fs::write(folder.0.join("long.txt"), text).unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.open_path(folder.0.join("long.txt"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let edge = shell.hits.rect_of(&Hit::SidebarSash).unwrap();
    let (x, y) = (edge.x + edge.w * 0.5, 300.0);
    shell.event(Event::PointerMove { x, y });
    shell.event(Event::press(x, y));
    frame(&mut view, &mut shell);

    // Over the tree, the tabs and the text, holding the edge: as if still on it.
    let width = shell.sidebar_width;
    let mut pictures = Vec::new();
    for to in [(x, y), (x, 46.0), (x, 66.0), (x, 500.0)] {
        shell.event(Event::PointerMove { x: to.0, y: to.1 });
        frame(&mut view, &mut shell);
        assert_eq!(shell.sidebar_width, width);
        shot(&view, &format!("held-{}", pictures.len()));
        pictures.push(view.pixels().unwrap());
    }
    assert!(pictures.windows(2).all(|pair| pair[0] == pair[1]), "something answered to the pointer");

    // Let go, what is under the pointer answers again.
    shell.event(Event::release(x, 500.0));
    shell.event(Event::PointerMove { x: x - 40.0, y: 46.0 });
    frame(&mut view, &mut shell);
    assert!(pictures[0] != view.pixels().unwrap());
}

#[test]
fn a_press_on_a_blank_place_takes_the_keys_from_a_field() {
    use crate::ui::shell::settings_page::SettingsHit;
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.run(Command::Do(Action::OpenSettings));
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    let hit = |hit| Hit::Settings(pane, hit);
    shell.event(Event::Text('a'));
    frame(&mut view, &mut shell);
    assert_eq!(shell.pages.settings.search.text(), "a");
    // The left margin of the page, beside everything on it.
    let area = shell.hits.rect_of(&hit(SettingsHit::Blank)).unwrap();
    let (x, y) = (area.x + 4.0, area.y + area.h - 4.0);
    assert_eq!(shell.hits.at(x, y), Some(hit(SettingsHit::Blank)));
    shell.event(Event::press(x, y));
    shell.event(Event::release(x, y));
    shell.event(Event::Text('b'));
    frame(&mut view, &mut shell);
    shot(&view, "blurred");
    assert_eq!(shell.pages.settings.search.text(), "a");
    // The field takes them again when pressed.
    click(&mut shell, hit(SettingsHit::Search));
    shell.event(Event::Text('c'));
    assert_eq!(shell.pages.settings.search.text(), "ac");
}

#[test]
fn fonts_are_added_from_a_searched_list_ordered_and_removed() {
    use crate::ui::shell::font_stack::{FontAct, FontTarget};
    use crate::ui::shell::settings_page::SettingsHit;
    let folder = Folder::new("fonts");
    let mut shell = shell();
    shell.settings_file = Some(folder.0.join("settings.json"));
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.run(Command::Do(Action::OpenSettings));
    frame(&mut view, &mut shell);
    shell.pages.settings.search.set("font family");
    frame(&mut view, &mut shell);
    shot(&view, "fonts");
    let pane = shell.workspace.active_pane();
    let hit = |target, act| Hit::Settings(pane, SettingsHit::Font(target, act));
    let editor = |act| hit(FontTarget::Editor, act);

    // Typed into the list's own search, and Enter takes the first match.
    for name in ["consolas", "courier new"] {
        click(&mut shell, editor(FontAct::Add));
        frame(&mut view, &mut shell);
        for letter in name.chars() {
            shell.event(Event::Text(letter));
        }
        frame(&mut view, &mut shell);
        frame(&mut view, &mut shell);
        shot(&view, "fonts-list");
        chord(&mut shell, Key::Enter, false, false);
        frame(&mut view, &mut shell);
        frame(&mut view, &mut shell);
    }
    let stack = |shell: &Shell| shell.settings.editor_font.family.to_lowercase();
    assert_eq!(stack(&shell), "consolas, courier new");
    shot(&view, "fonts-stack");
    click(&mut shell, editor(FontAct::Up(1)));
    frame(&mut view, &mut shell);
    assert_eq!(stack(&shell), "courier new, consolas");
    click(&mut shell, editor(FontAct::Remove(0)));
    frame(&mut view, &mut shell);
    assert_eq!(stack(&shell), "consolas");
    click(&mut shell, editor(FontAct::Reset));
    frame(&mut view, &mut shell);
    assert_eq!(stack(&shell), "");
    // Escape leaves the list with nothing added.
    click(&mut shell, editor(FontAct::Add));
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Escape, false, false);
    frame(&mut view, &mut shell);
    assert_eq!(stack(&shell), "");
}

#[test]
fn terminals_and_file_associations_are_added_on_the_settings_page() {
    use crate::features::settings::registry::Area;
    use super::settings_page::SettingsHit;
    let folder = Folder::new("cards");
    let mut shell = shell();
    shell.settings_file = Some(folder.0.join("settings.json"));
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.run(Command::Do(Action::OpenSettings));
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    let hit = |hit| Hit::Settings(pane, hit);
    let typed = |shell: &mut Shell, text: &str| {
        for letter in text.chars() {
            shell.event(Event::Text(letter));
        }
    };

    shell.pages.settings.area = Some(Area::Terminal);
    shell.pages.settings.scroll = 10_000.0;
    frame(&mut view, &mut shell);
    shot(&view, "settings-terminal-end");
    shell.pages.settings.search.set("default shell");
    shell.pages.settings.scroll = 0.0;
    frame(&mut view, &mut shell);
    click(&mut shell, hit(SettingsHit::ShellEdit(None)));
    frame(&mut view, &mut shell);
    // Nothing typed: it says why and stays open.
    chord(&mut shell, Key::Enter, false, false);
    frame(&mut view, &mut shell);
    shot(&view, "settings-shell-form");
    typed(&mut shell, "Mine");
    chord(&mut shell, Key::Tab, false, false);
    typed(&mut shell, "cmd.exe");
    chord(&mut shell, Key::Enter, false, false);
    assert_eq!(shell.settings.terminal_profiles.len(), 1);
    assert!(shell.pages.settings.cards.shell.is_none());
    let id = shell.settings.terminal_profiles[0].id;
    frame(&mut view, &mut shell);
    shot(&view, "settings-shells");

    shell.pages.settings.search.set("file associations");
    shell.pages.settings.scroll = 0.0;
    frame(&mut view, &mut shell);
    click(&mut shell, hit(SettingsHit::AssocField(0)));
    typed(&mut shell, "*.conf");
    chord(&mut shell, Key::Tab, false, false);
    typed(&mut shell, "ini");
    chord(&mut shell, Key::Enter, false, false);
    frame(&mut view, &mut shell);
    shot(&view, "settings-associations");
    assert_eq!(shell.settings.file_associations.len(), 1);

    shell.pages.settings.search.set("default shell");
    frame(&mut view, &mut shell);
    click(&mut shell, hit(SettingsHit::ShellRemove(id)));
    assert!(shell.settings.terminal_profiles.is_empty());
}

#[test]
fn a_row_keeps_its_tools_while_the_pointer_is_on_one() {
    use super::keymap_page::KeymapHit;
    use super::settings_page::SettingsHit;
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.run(Command::Do(Action::OpenKeymap));
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    let (_, lines) = shell.pages.keymap.shown();
    let row = shell.hits.rect_of(&Hit::Keymap(pane, KeymapHit::Row(lines[0]))).unwrap();
    let edit = Hit::Keymap(pane, KeymapHit::Edit(lines[0]));
    let over = |shell: &mut Shell, view: &mut Offscreen, x: f32, y: f32| {
        shell.event(Event::PointerMove { x, y });
        frame(view, shell);
    };
    over(&mut shell, &mut view, row.x + 20.0, row.y + row.h * 0.5);
    let tool = shell.hits.rect_of(&edit).expect("the tools show on the row under the pointer");
    over(&mut shell, &mut view, tool.x + tool.w * 0.5, tool.y + tool.h * 0.5);
    frame(&mut view, &mut shell);
    assert!(shell.hits.rect_of(&edit).is_some(), "the tools stay while one of them is pointed at");
    shot(&view, "keymap-tool-hover");

    shell.run(Command::Do(Action::OpenSettings));
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    let area = crate::features::settings::registry::Area::Appearance;
    let cell = shell.hits.rect_of(&Hit::Settings(pane, SettingsHit::Area(area))).unwrap();
    over(&mut shell, &mut view, cell.x + 20.0, cell.y + 20.0);
    shot(&view, "settings-index-hover");
}

#[test]
fn a_failure_takes_the_line_and_stays_in_the_history() {
    use super::notices::NoticeHit;
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    let bell = Hit::Notice(NoticeHit::Bell);
    assert!(shell.hits.rect_of(&bell).is_none(), "no bell without a history");

    shell.report_failure("git", "Git", "Pull failed", "local changes would be overwritten\nsrc/main.rs".into(), None);
    shell.report_failure("explorer", "Explorer", "Could not change the file", "access is denied".into(), None);
    frame(&mut view, &mut shell);
    let newest = shell.notices.current().unwrap().id;
    shot(&view, "notice-line");

    click(&mut shell, bell);
    for _ in 0..20 {
        frame(&mut view, &mut shell);
    }
    click(&mut shell, Hit::Notice(NoticeHit::Row(newest)));
    for _ in 0..20 {
        frame(&mut view, &mut shell);
    }
    shot(&view, "notice-history");
    assert_eq!(shell.notices.center.unread_count(), 1);

    click(&mut shell, Hit::Notice(NoticeHit::Run(newest, 0)));
    frame(&mut view, &mut shell);
    assert!(shell.terminals.open, "Show in Output opens the panel");
    shot(&view, "notice-output");

    chord(&mut shell, Key::Escape, false, false);
    frame(&mut view, &mut shell);
    assert!(!shell.notices.open);
    click(&mut shell, Hit::Notice(NoticeHit::Dismiss(newest)));
    frame(&mut view, &mut shell);
    assert_ne!(shell.notices.current().unwrap().id, newest);
    let last = shell.notices.current().unwrap().id;
    click(&mut shell, Hit::Notice(NoticeHit::Dismiss(last)));
    frame(&mut view, &mut shell);
    assert!(shell.hits.rect_of(&bell).is_none() && shell.notices.current().is_none());
}

#[test]
fn a_file_is_read_off_the_ui_thread_and_the_newest_request_wins() {
    let folder = std::env::temp_dir().join(format!("loog-shell-loading-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (first, second) = (folder.join("first.txt"), folder.join("second.txt"));
    std::fs::write(&first, "one").unwrap();
    std::fs::write(&second, "two").unwrap();
    let mut shell = shell();
    shell.loading.start(|| {});
    shell.open_path(first.clone(), OpenMode::Permanent);
    shell.open_path(second.clone(), OpenMode::Permanent);
    assert!(shell.workspace.file_id_for_path(&second).is_none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while shell.loading.pending.is_some() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
        shell.apply_loads();
    }
    assert!(shell.workspace.file_id_for_path(&first).is_none());
    assert!(shell.workspace.file_id_for_path(&second).is_some());
    std::fs::remove_dir_all(folder).ok();
}

#[test]
fn a_very_long_line_is_reached_past_what_one_shaping_holds() {
    use loog_editor_core::text::{DisplayMap, TextBuffer};
    let mut shell = shell();
    shell.code.resize(1.0);
    let buffer = TextBuffer::new("x".repeat(60_000));
    let map = DisplayMap::new(&buffer, None, &[]);
    let area = Rect::new(0.0, 0.0, 800.0, 400.0);
    let scroll = (50_000.0 * shell.code.column, 0.0);
    let view = crate::ui::code::View { area, scroll };
    let (x, y) = shell.code.point_of(&buffer, &map, view, 50_040);
    assert!(x > 0.0 && x < area.w, "{x}");
    assert_eq!(shell.code.offset_at(&buffer, &map, view, x + 0.5, y + 1.0), 50_040);
}

#[test]
fn a_link_opens_its_file_at_the_place_it_names_and_shows_a_page() {
    use crate::features::deeplink::{parse_url, Batch, Origin, Request as Link};
    let folder = Folder::new("links");
    let main = folder.0.join("src").join("main.rs");
    let mut shell = shell();
    let url = format!("{}&line=3&column=9", links::path_link(&main));
    let batch = |requests| Batch { origin: Some(Origin::Url), requests, errors: Vec::new() };
    shell.apply_links(batch(vec![parse_url(&url).unwrap()]));
    assert_eq!(shell.workspace.active_path(), Some(main.as_path()));
    assert_eq!(shell.workspace.active_editor().unwrap().line_col(), (2, 8));
    shell.apply_links(batch(vec![parse_url("loog://page/settings").unwrap()]));
    assert_eq!(shell.page_focus(), Some(crate::app::workspace::AppPage::Settings));
    // An address that is not allowed never reaches the dialog.
    shell.apply_links(batch(vec![Link::Clone { url: "file:///etc".into() }]));
    assert!(shell.prompt.is_none());
}

#[test]
fn a_hint_is_never_up_with_what_lies_over_its_button() {
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Char('`'), true, false);
    frame(&mut view, &mut shell);
    let hinted = |shell: &Shell| {
        let nodes = shell.controls.ui.nodes();
        nodes.iter().any(|node| node.role == loog_render::Role::Text && node.name == "More Actions")
    };
    let tool = Hit::TerminalTool(super::terminal::Tool::More);
    let button = shell.hits.rect_of(&tool).unwrap();
    let (x, y) = (button.x + button.w * 0.5, button.y + button.h * 0.5);
    let rest = |shell: &mut Shell, view: &mut Offscreen| {
        shell.event(Event::PointerMove { x: 1.0, y: 1.0 });
        shell.event(Event::PointerMove { x, y });
        frame(view, shell);
    };
    rest(&mut shell, &mut view);
    assert!(hinted(&shell), "resting on the button");
    // Pressed: the menu comes and the hint goes, also once the menu is shut
    // with the pointer still there.
    click(&mut shell, tool);
    frame(&mut view, &mut shell);
    assert!(shell.popup.is_some() && !hinted(&shell), "beside its menu");
    chord(&mut shell, Key::Escape, false, false);
    frame(&mut view, &mut shell);
    assert!(shell.popup.is_none() && !hinted(&shell), "after the press");
    rest(&mut shell, &mut view);
    assert!(hinted(&shell), "having left and come back");
    // Something opened by a key covers it too.
    chord(&mut shell, Key::Char('P'), true, true);
    frame(&mut view, &mut shell);
    assert!(shell.palette.is_some() && !hinted(&shell), "under the palette");
    for id in shell.terminals.ids() {
        shell.close_terminal(id);
    }
}

#[test]
fn a_terminal_dragged_off_its_strip_gets_a_place_of_its_own() {
    use crate::domain::application_layout::Placement;
    use crate::domain::pane_layout::Direction;
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Char('`'), true, false);
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::TerminalTool(super::terminal::Tool::New));
    frame(&mut view, &mut shell);
    let ids = shell.terminals.ids();
    assert_eq!(ids.len(), 2);
    // Takes a tab off its strip and lets go on the zone of the miniature.
    let drag = |shell: &mut Shell, view: &mut Offscreen, id: u64, wanted: &dyn Fn(&Placement) -> bool, name: &str| {
        frame(view, shell);
        let tab = shell.hits.rect_of(&Hit::TerminalTab(id)).unwrap();
        let (x, y) = (tab.x + 10.0, tab.y + tab.h * 0.5);
        shell.event(Event::press(x, y));
        shell.event(Event::PointerMove { x, y: y - 80.0 });
        let zone = shell.terminal_map.as_ref().expect("the miniature").zone(wanted).expect("a zone");
        let (x, y) = (zone.x + zone.w * 0.5, zone.y + zone.h * 0.5);
        shell.event(Event::PointerMove { x, y });
        frame(view, shell);
        shot(view, name);
        shell.event(Event::release(x, y));
        frame(view, shell);
        assert!(shell.terminal_map.is_none() && shell.drag.is_none());
    };
    let edge = |placement: &Placement| *placement == Placement::Outer(Direction::Right);
    drag(&mut shell, &mut view, ids[1], &edge, "terminal-map");
    shot(&view, "terminal-free");
    // It has a region at the right edge, and the panel keeps the other.
    let &[(region, area)] = shell.free.regions.as_slice() else { panic!("{:?}", shell.free.regions) };
    assert!((area.x + area.w - WIDTH as f32).abs() < 1.0, "{area:?}");
    assert_eq!(shell.region_ids(region), [ids[1]]);
    assert_eq!(shell.region_ids(super::free::DOCK), [ids[0]]);
    assert_eq!(shell.terminals.grids.len(), 2);
    assert!(shell.hits.rect_of(&Hit::TerminalStrip(region)).is_some());
    // A split there stays there.
    let split = shell.hits.rect_of(&Hit::TerminalStrip(region)).unwrap();
    assert!(split.y < area.y + 30.0);
    shell.run(Command::Terminal(super::terminal::TerminalAct::Split(ids[1])));
    frame(&mut view, &mut shell);
    assert_eq!(shell.region_ids(region).len(), 2);
    // Its list of terminals, and closing all of them, stay within it.
    let listed = |shell: &mut Shell, view: &mut Offscreen, of: u64| {
        shell.terminals.select(of);
        shell.terminal_sessions_menu();
        frame(view, shell);
        let rows = shell.popup.take().unwrap().rows.len();
        frame(view, shell);
        rows
    };
    assert_eq!(listed(&mut shell, &mut view, ids[1]), 2);
    assert_eq!(listed(&mut shell, &mut view, ids[0]), 1);
    // Its edge is dragged.
    let (grip_index, grip) = (0..shell.free.dividers.len())
        .find_map(|index| {
            let rect = shell.hits.rect_of(&Hit::FreeSash(index, false))?;
            ((rect.x + rect.w * 0.5 - area.x).abs() < 1.0).then_some((index, rect))
        })
        .expect("the edge of the region");
    let (x, y) = (grip.x + grip.w * 0.5, grip.y + grip.h * 0.5);
    shell.event(Event::press(x, y));
    assert!(shell.drag == Some(Drag::FreeSash(grip_index)));
    shell.event(Event::PointerMove { x: x - 60.0, y });
    shell.event(Event::release(x - 60.0, y));
    frame(&mut view, &mut shell);
    assert!(shell.free.regions[0].1.w > area.w + 40.0, "{:?}", shell.free.regions);
    // Escape lets go of a drag without moving anything.
    let tab = shell.hits.rect_of(&Hit::TerminalTab(ids[1])).unwrap();
    shell.event(Event::press(tab.x + 10.0, tab.y + tab.h * 0.5));
    shell.event(Event::PointerMove { x: 400.0, y: 200.0 });
    assert!(shell.terminal_map.is_some());
    chord(&mut shell, Key::Escape, false, false);
    assert!(shell.terminal_map.is_none() && shell.drag.is_none());
    // Back among the panel's tabs, the usual layout returns.
    for id in shell.region_ids(region) {
        let home = |placement: &Placement| matches!(placement, Placement::Tabs(4));
        drag(&mut shell, &mut view, id, &home, "terminal-map-back");
    }
    assert!(shell.free.tree.is_none() && shell.free.regions.is_empty());
    assert_eq!(shell.region_ids(super::free::DOCK).len(), 3);
    for id in shell.terminals.ids() {
        shell.close_terminal(id);
    }
}

#[test]
fn a_folders_project_settings_apply_to_what_is_in_it() {
    use crate::features::terminal::ShellKind;
    let folder = Folder::new("project-settings");
    let file = folder.0.join(".loog/settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        r#"{ "default_shell": "bash",
             "editor": { "soft_wrap": true, "tab_width": 8 },
             "file_associations": [{ "pattern": "*.txt", "language": "rust" }] }"#,
    )
    .unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(1100, 640, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.open_path(folder.0.join("notes.txt"), OpenMode::Permanent);
    frame(&mut view, &mut shell);

    let pane = shell.workspace.active_pane();
    let settings = shell.editor_settings(pane);
    assert!(settings.soft_wrap);
    assert_eq!(settings.tab_width, 8);
    assert_eq!(shell.workspace.active_meta().unwrap().lang.name(), "rust");
    assert_eq!(shell.project_shell(&folder.0), Some(ShellKind::Bash));

    // What is saved to the file takes effect at once.
    std::fs::write(&file, r#"{ "editor": { "tab_width": 3 } }"#).unwrap();
    shell.open_path(file.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let id = shell.workspace.active_document().unwrap();
    shell.saved_file(id);
    shell.open_path(folder.0.join("notes.txt"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    assert_eq!(shell.editor_settings(pane).tab_width, 3);
    assert_ne!(shell.workspace.active_meta().unwrap().lang.name(), "rust");
    assert_eq!(shell.project_shell(&folder.0), None);
}

#[test]
fn markdown_is_wrapped_unless_the_user_says_otherwise() {
    let folder = Folder::new("markdown-wrap");
    std::fs::write(folder.0.join("guide.md"), "# Guide\n").unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(1100, 640, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.join("guide.md"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    assert!(shell.editor_settings(pane).soft_wrap);

    let mut settings = shell.settings.clone();
    settings.editor_languages.insert("markdown".into(), serde_json::from_str(r#"{ "soft_wrap": false }"#).unwrap());
    shell.apply_settings(&settings);
    frame(&mut view, &mut shell);
    assert!(!shell.editor_settings(pane).soft_wrap);
}

#[test]
fn the_terminal_follows_the_editor_font_and_weights_are_drawn() {
    let mut shell = shell();
    let mut view = Offscreen::new(1100, 640, 1.0, GpuPreference::default()).unwrap();
    // How much of its cell a letter of the editor's face covers.
    let ink = |shell: &mut Shell| {
        let line = shell.code.shape("m");
        let mut coverage = Vec::new();
        line.glyphs[0].face.rasterize(line.glyphs[0].glyph, line.px, 0, &mut coverage);
        coverage.iter().map(|&value| u32::from(value)).sum::<u32>()
    };
    frame(&mut view, &mut shell);
    let (built_in, regular) = (shell.code.column, ink(&mut shell));

    // A face narrower than the built-in one.
    let mut settings = shell.settings.clone();
    settings.editor_font.family = "Consolas".into();
    shell.apply_settings(&settings);
    frame(&mut view, &mut shell);
    assert!(shell.code.column < built_in);
    assert_eq!(shell.terminal_code.column, shell.code.column);

    settings.editor_font.family.clear();
    settings.editor_font.weight = 700;
    shell.apply_settings(&settings);
    frame(&mut view, &mut shell);
    assert!(ink(&mut shell) > regular);
}

#[test]
fn the_interface_font_follows_the_editor_font_until_it_names_its_own() {
    let folder = Folder::new("interface-font");
    let mut shell = shell();
    shell.settings_file = Some(folder.0.join("settings.json"));
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.run(Command::Do(Action::OpenSettings));
    shell.pages.settings.search.set("font");
    frame(&mut view, &mut shell);
    let built_in = view.pixels().unwrap();

    let mut settings = shell.settings.clone();
    settings.editor_font.family = "Consolas".into();
    shell.apply_settings(&settings);
    frame(&mut view, &mut shell);
    let first = |shell: &Shell| (shell.families.0[0].clone(), shell.families.1[0].clone());
    assert_eq!(first(&shell), ("Consolas".to_owned(), "Consolas".to_owned()));
    let followed = view.pixels().unwrap();
    assert!(followed != built_in);

    settings.ui_font_family = "Segoe UI".into();
    shell.apply_settings(&settings);
    // `frame` also checks that nothing of the old face is left on screen.
    frame(&mut view, &mut shell);
    assert_eq!(first(&shell), ("Segoe UI".to_owned(), "Consolas".to_owned()));
    assert!(view.pixels().unwrap() != followed);
    shot(&view, "interface-font");
}

#[test]
fn a_long_line_has_a_scrollbar_across() {
    let folder = Folder::new("across");
    let long = format!("short\nlet line = \"{}\";\n", "abcdefghij".repeat(40));
    std::fs::write(folder.0.join("long.rs"), long).unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(1100, 640, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.join("long.rs"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let pane = shell.workspace.active_pane();
    let area = shell.pane_area_of(pane).unwrap();
    let from = (area.x + 120.0, area.y + area.h - 4.0);
    shell.event(Event::PointerMove { x: from.0, y: from.1 });
    frame(&mut view, &mut shell);
    shell.event(Event::press(from.0, from.1));
    frame(&mut view, &mut shell);
    shell.event(Event::PointerMove { x: from.0 + 4000.0, y: from.1 });
    frame(&mut view, &mut shell);
    shot(&view, "across");
    shell.event(Event::release(from.0 + 4000.0, from.1));
    frame(&mut view, &mut shell);

    // Dragged to the end: as far as the longest line goes, and no further.
    let (x, _) = shell.workspace.scroll(pane);
    assert!(x > 1000.0, "{x}");
    shell.scroll_pane(pane, x + 500.0, 0.0);
    assert_eq!(shell.workspace.scroll(pane).0, x);
    assert_eq!(shell.workspace.active_editor().unwrap().cursor(), 0);
}

#[test]
fn the_caret_glides_to_where_it_is_sent_and_blinks_there() {
    let folder = Folder::new("caret");
    std::fs::write(folder.0.join("lines.txt"), "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n").unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(1100, 640, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.join("lines.txt"), OpenMode::Permanent);
    frame(&mut view, &mut shell);

    // Pictures just after a move down the file, part of the way, and after.
    let mut moved = |shell: &mut Shell, at: f64| {
        for _ in 0..5 {
            chord(shell, Key::Down, false, false);
        }
        [0.0, 0.04, 0.2, 0.6, 1.1].map(|after| {
            view.frame(shell, at + after).unwrap();
            view.pixels().unwrap()
        })
    };
    let [_, midway, there, hidden, back] = moved(&mut shell, 1000.0);
    assert!(midway != there, "the caret does not travel");
    assert!(there != hidden, "the caret does not blink");
    assert!(there == back);

    // Turned off, it is where it belongs at once, and still blinks.
    shell.settings.smooth_caret = false;
    chord(&mut shell, Key::Home, true, false);
    let [first, midway, there, hidden, _] = moved(&mut shell, 2000.0);
    assert!(first == there && midway == there);
    assert!(there != hidden);
}

#[test]
fn the_caret_travels_breathes_and_rings_in_the_chosen_manner() {
    use crate::features::settings::rules::{CaretBlink, CaretMotionStyle};
    let folder = Folder::new("caret-manners");
    let line = "let value = compute(first, second); // somewhere to go\n";
    std::fs::write(folder.0.join("lines.rs"), line.repeat(30)).unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(1100, 640, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.join("lines.rs"), OpenMode::Permanent);
    frame(&mut view, &mut shell);

    let mut at = 1000.0;
    let mut pictures = |shell: &mut Shell, name: &str| {
        at += 10.0;
        for _ in 0..12 {
            chord(shell, Key::Down, false, false);
        }
        chord(shell, Key::End, false, false);
        let taken = [0.0, 0.07, 0.34, 1.5].map(|after| {
            view.frame(shell, at + after).unwrap();
            if after == 0.07 {
                shot(&view, name);
            }
            view.pixels().unwrap()
        });
        chord(shell, Key::Home, true, false);
        view.frame(shell, at + 5.0).unwrap();
        view.frame(shell, at + 6.0).unwrap();
        taken
    };
    let mut ways = Vec::new();
    for (style, name) in [
        (CaretMotionStyle::Glide, "caret-glide"),
        (CaretMotionStyle::Trail, "caret-trail"),
        (CaretMotionStyle::Spring, "caret-spring"),
        (CaretMotionStyle::Arc, "caret-arc"),
    ] {
        shell.settings.caret_motion = style;
        let [_, midway, ..] = pictures(&mut shell, name);
        assert!(!ways.contains(&midway), "{name} looks like another");
        ways.push(midway);
    }

    let [_, plain, landed, _] = pictures(&mut shell, "caret-plain");
    shell.settings.caret_squash = true;
    let [_, squashed, ..] = pictures(&mut shell, "caret-squash");
    assert!(plain != squashed);
    shell.settings.caret_squash = false;
    shell.settings.caret_landing = true;
    let [.., ringed, _] = pictures(&mut shell, "caret-ring");
    assert!(ringed != landed, "no ring where it landed");

    // Breathing, it is part of the way out between one blink and the next.
    shell.settings.caret_landing = false;
    shell.settings.caret_blink = CaretBlink::Breathe;
    let at = 2000.0;
    chord(&mut shell, Key::Down, false, false);
    let seen = [0.2, 0.75, 1.2].map(|after| {
        view.frame(&mut shell, at + after).unwrap();
        view.pixels().unwrap()
    });
    assert!(seen[0] != seen[1] && seen[1] != seen[2] && seen[0] != seen[2]);
}

#[test]
fn everything_is_read_out_and_reached_from_the_keyboard() {
    use loog_render::{Action, App, Role};
    let folder = Folder::new("reach");
    std::fs::write(folder.0.join("alpha.rs"), "fn alpha() {}\nlet second = 2;\n").unwrap();
    std::fs::write(folder.0.join("beta.rs"), "fn beta() {}\n").unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(1100, 640, 1.0, GpuPreference::default()).unwrap();
    shell.add_folder(folder.0.clone());
    shell.open_path(folder.0.join("alpha.rs"), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);

    let tree = |shell: &Shell| {
        let mut nodes = Vec::new();
        shell.access(&mut nodes);
        nodes
    };
    // Words and text are gathered from when a screen reader first asks.
    assert!(tree(&shell).iter().all(|n| n.text.is_none()));
    frame(&mut view, &mut shell);
    let nodes = tree(&shell);
    for part in ["Title bar", "Side bar", "Editor", "Status bar"] {
        assert!(nodes.iter().any(|n| n.role == Role::Group && n.name == part), "no {part}");
    }
    let unnamed: Vec<_> = nodes.iter().filter(|n| n.name.is_empty()).map(|n| n.rect).collect();
    assert!(unnamed.is_empty(), "nameless: {unnamed:?}");
    assert!(nodes.iter().any(|n| n.role == Role::Button && n.name == "Close window"));
    let text = nodes.iter().find(|n| n.role == Role::Document).unwrap();
    assert!(text.focused && text.name == "alpha.rs");
    assert!(text.text.as_ref().unwrap().text.contains("let second = 2;"));

    // What a screen reader invokes is what a click does.
    let beta = nodes.iter().find(|n| n.role == Role::ListItem && n.name.contains("beta.rs")).unwrap().id;
    assert!(shell.act(beta, Action::Invoke));
    frame(&mut view, &mut shell);
    let opened = |shell: &Shell| shell.workspace.meta(shell.workspace.pane_document(shell.workspace.active_pane()).unwrap()).unwrap().name.clone();
    assert_eq!(opened(&shell), "beta.rs");

    // F6 leaves the text for the next part, Tab goes through it, Escape returns.
    let on = |shell: &Shell| tree(shell).into_iter().find(|n| n.focused).map(|n| n.name);
    let mut parts = std::collections::HashSet::new();
    for _ in 0..6 {
        chord(&mut shell, Key::F(6), false, false);
        frame(&mut view, &mut shell);
        parts.insert(on(&shell));
    }
    assert!(parts.len() >= 4, "{parts:?}");
    for _ in 0..8 {
        if matches!(shell.reach.at, Some(Hit::SideTab(_) | Hit::Tree(_))) {
            break;
        }
        chord(&mut shell, Key::F(6), false, false);
        frame(&mut view, &mut shell);
    }
    assert!(matches!(shell.reach.at, Some(Hit::SideTab(_) | Hit::Tree(_))), "F6 never reached the side bar: {:?}", shell.reach.entries.iter().map(|e| (e.hit, e.region, e.node.name.clone())).collect::<Vec<_>>());
    let first = on(&shell);
    chord(&mut shell, Key::Tab, false, false);
    frame(&mut view, &mut shell);
    assert_ne!(on(&shell), first);
    shot(&view, "reach-ring");
    // On a control, typing writes nothing.
    let before = tree(&shell).into_iter().find_map(|n| n.text).unwrap().text.clone();
    shell.typed('x');
    frame(&mut view, &mut shell);
    assert_eq!(tree(&shell).into_iter().find_map(|n| n.text).unwrap().text, before);
    // A file of the tree is opened with Enter.
    let mut seen = Vec::new();
    for _ in 0..40 {
        if on(&shell).is_some_and(|name| name.contains("alpha.rs")) && matches!(shell.reach.at, Some(Hit::Tree(_))) {
            break;
        }
        chord(&mut shell, Key::Tab, false, false);
        frame(&mut view, &mut shell);
        seen.push((shell.reach.at, on(&shell)));
    }
    assert!(matches!(shell.reach.at, Some(Hit::Tree(_))), "Tab never reached the file: {seen:?}");
    chord(&mut shell, Key::Enter, false, false);
    frame(&mut view, &mut shell);
    assert_eq!(opened(&shell), "alpha.rs");
    chord(&mut shell, Key::Escape, false, false);
    assert!(shell.reach.at.is_none());

    // Selecting through the screen reader.
    frame(&mut view, &mut shell);
    let text = tree(&shell).into_iter().find(|n| n.role == Role::Document).unwrap();
    assert!(shell.act(text.id, Action::Select { anchor: 0, caret: 2 }));
    let editor = shell.workspace.editor(shell.workspace.active_pane()).unwrap();
    assert_eq!(editor.selected_text(), Some("fn"));
}

/// The components the example gallery asks for, read from its source, drawn
/// page by page as the window draws an extension's panel.
#[test]
fn the_components_an_extension_asks_for_are_drawn_and_answer() {
    use crate::features::extensions::ui::*;
    use loog_extension_host::components::Component;
    let source = include_str!("../../../examples/extensions/component-gallery/src/lib.rs");
    let listed: Vec<(Component, f32)> = source
        .lines()
        .filter(|line| line.starts_with("    (\"") && line.contains("r#\"") || line.starts_with("    (\"separator\"") || line.starts_with("    (\"spinner\""))
        .map(|line| {
            let name = line.split('"').nth(1).unwrap();
            let props = match line.split_once("r#\"") {
                Some((_, rest)) => rest.split("\"#").next().unwrap(),
                None => "{}",
            };
            let height: f32 = line.trim_end().trim_end_matches("),").rsplit(", ").next().unwrap().parse().unwrap();
            (Component::parse(name, props).unwrap_or_else(|error| panic!("{error}")), height)
        })
        .collect();
    assert_eq!(listed.len(), 102);

    let node = |id: u64, parent: Option<u64>, width: f32, height: Option<f32>, component: Option<Component>| FlatNode {
        node: id,
        parent,
        attachment: if parent.is_some() {
            Attachment::Detached
        } else {
            Attachment::Relative { target: "window.overlays".into(), relation: Relation::Append, order: 0 }
        },
        properties: Properties {
            id: format!("n{id}").into(),
            kind: Kind::Column,
            text: None,
            icon: None,
            foreground: None,
            background: None,
            width: Some(width),
            height,
            padding: if parent.is_some() { 0.0 } else { 12.0 },
            gap: if parent.is_some() { 0.0 } else { 14.0 },
            visible: true,
            label: None,
            cursor: None,
            style: Style::default(),
            control: None,
            component: component.map(std::sync::Arc::new),
            list: Listing::default(),
        },
        motion: Default::default(),
    };

    for (page, chunk) in listed.chunks(5).enumerate() {
        let height = chunk.iter().map(|c| c.1.abs() + 14.0).sum::<f32>() + 200.0;
        let mut view = Offscreen::new(WIDTH, (height as u32).max(HEIGHT), 1.0, GpuPreference::default()).unwrap();
        let mut shell = shell();
        let mut nodes = vec![node(1, None, 460.0, None, None)];
        for (at, (component, height)) in chunk.iter().enumerate() {
            // A negative height is the component's own to choose.
            let height = (*height > 0.0).then_some(*height);
            nodes.push(node(at as u64 + 2, Some(1), 436.0, height, Some(component.clone())));
        }
        let mut model = Model::default();
        model.begin_session(1);
        model.replace(1, "test.gallery".into(), 1, nodes);
        shell.widgets.roots = model.roots();
        frame(&mut view, &mut shell);
        frame(&mut view, &mut shell);
        shot(&view, &format!("components-{page}"));
        assert!(!shell.widgets.parts.is_empty(), "page {page}");

        // The first alert's button is one of the parts, and says so when pressed.
        if page == 0 {
            let button = shell.controls.ui.nodes().iter().find(|node| node.name == "Undo").expect("drawn").rect;
            let (x, y) = (button.x + button.w * 0.5, button.y + button.h * 0.5);
            shell.event(Event::PointerMove { x, y });
            shell.event(Event::press(x, y));
            shell.event(Event::release(x, y));
            frame(&mut view, &mut shell);
            assert_eq!(shell.widgets.told, [Payload::Component { action: "action", value: "null".into() }]);
        }
    }
}

/// What a person does to a form component is told, and what the extension
/// gives afterwards is shown without undoing it.
#[test]
fn a_form_component_tells_what_was_made_of_it() {
    use crate::features::extensions::ui::*;
    use loog_extension_host::components::Component;
    let node = |id: u64, parent: Option<u64>, component: Option<(&str, &str)>| FlatNode {
        node: id,
        parent,
        attachment: match parent {
            Some(_) => Attachment::Detached,
            None => Attachment::Relative { target: "window.overlays".into(), relation: Relation::Append, order: 0 },
        },
        properties: Properties {
            id: format!("n{id}").into(),
            kind: Kind::Column,
            text: None,
            icon: None,
            foreground: None,
            background: None,
            width: Some(360.0),
            height: parent.map(|_| 36.0),
            padding: 12.0 * f32::from(u8::from(parent.is_none())),
            gap: 12.0,
            visible: true,
            label: None,
            cursor: None,
            style: Style::default(),
            control: None,
            component: component.map(|(name, props)| std::sync::Arc::new(Component::parse(name, props).unwrap())),
            list: Listing::default(),
        },
        motion: Default::default(),
    };
    let form = |typed: &str| {
        let input = format!(r#"{{"name":"Name","value":"{typed}"}}"#);
        let mut model = Model::default();
        model.begin_session(1);
        let nodes = vec![
            node(1, None, None),
            node(2, Some(1), Some(("checkbox", r#"{"text":"Format on save"}"#))),
            node(3, Some(1), Some(("input", &input))),
            node(4, Some(1), Some(("select", r#"{"name":"Theme","options":[{"text":"Dark"},{"text":"Light"}]}"#))),
        ];
        model.replace(1, "test.form".into(), 1, nodes);
        model.roots()
    };
    let told = |value: &str| Payload::Component { action: "change", value: value.into() };

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.widgets.roots = form("");
    frame(&mut view, &mut shell);
    let place = |shell: &Shell, name: &str| {
        let found = shell.controls.ui.nodes().iter().find(|node| node.name == name).expect("drawn");
        (found.rect.x + 8.0, found.rect.y + found.rect.h * 0.5)
    };
    let press = |shell: &mut Shell, (x, y): (f32, f32)| {
        shell.event(Event::PointerMove { x, y });
        shell.event(Event::press(x, y));
        shell.event(Event::release(x, y));
    };

    let tick = place(&shell, "Format on save");
    press(&mut shell, tick);
    frame(&mut view, &mut shell);
    assert_eq!(shell.widgets.told, [told("true")]);

    let field = place(&shell, "Name");
    press(&mut shell, field);
    for c in ['a', 'b'] {
        shell.event(Event::Text(c));
        frame(&mut view, &mut shell);
    }
    assert_eq!(shell.widgets.told[1..], [told(r#""a""#), told(r#""ab""#)]);
    assert_eq!(shell.copy(false), None);

    // The first of them given back late does not undo the second.
    shell.widgets.roots = form("a");
    frame(&mut view, &mut shell);
    assert_eq!(shell.controls.ui.nodes().iter().find(|n| n.name == "Name").unwrap().value.as_deref(), Some("ab"));
    // A value of the extension's own is shown, and is not told back.
    shell.widgets.roots = form("cleared");
    frame(&mut view, &mut shell);
    assert_eq!(shell.controls.ui.nodes().iter().find(|n| n.name == "Name").unwrap().value.as_deref(), Some("cleared"));
    assert_eq!(shell.widgets.told.len(), 3);

    // A list a component opens takes the pointer until something is chosen.
    let select = place(&shell, "Theme");
    press(&mut shell, select);
    frame(&mut view, &mut shell);
    shot(&view, "components-list");
    let light = place(&shell, "Light");
    press(&mut shell, light);
    frame(&mut view, &mut shell);
    assert_eq!(shell.widgets.told[3..], [told("1")]);
}

/// The ways around tell which was taken, and what scrolls keeps the wheel.
#[test]
fn a_navigation_component_tells_where_it_was_taken() {
    use crate::features::extensions::ui::*;
    use loog_extension_host::components::Component;
    let node = |id: u64, parent: Option<u64>, height: f32, component: Option<(&str, &str)>| FlatNode {
        node: id,
        parent,
        attachment: match parent {
            Some(_) => Attachment::Detached,
            None => Attachment::Relative { target: "window.overlays".into(), relation: Relation::Append, order: 0 },
        },
        properties: Properties {
            id: format!("n{id}").into(),
            kind: Kind::Column,
            text: None,
            icon: None,
            foreground: None,
            background: None,
            width: Some(360.0),
            height: parent.map(|_| height),
            padding: 12.0 * f32::from(u8::from(parent.is_none())),
            gap: 12.0,
            visible: true,
            label: None,
            cursor: None,
            style: Style::default(),
            control: None,
            component: component.map(|(name, props)| std::sync::Arc::new(Component::parse(name, props).unwrap())),
            list: Listing::default(),
        },
        motion: Default::default(),
    };
    let lines: Vec<String> = (0..30).map(|at| format!("\"row {at}\"")).collect();
    let scroll = format!(r#"{{"name":"Rows","lines":[{}]}}"#, lines.join(","));
    let nodes = vec![
        node(1, None, 0.0, None),
        node(2, Some(1), 40.0, Some(("tabs", r#"{"items":[{"text":"Account"},{"text":"Password"}]}"#))),
        node(3, Some(1), 80.0, Some(("accordion", r#"{"items":[{"title":"Animated?","body":"Yes"}]}"#))),
        node(4, Some(1), 36.0, Some(("navigation-menu", r#"{"entries":[{"text":"Products","links":[{"title":"Editor"}]}]}"#))),
        node(5, Some(1), 100.0, Some(("scroll-area", &scroll))),
    ];
    let mut model = Model::default();
    model.begin_session(1);
    model.replace(1, "test.ways".into(), 1, nodes);
    let changed = |value: &str| Payload::Component { action: "change", value: value.into() };

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.widgets.roots = model.roots();
    frame(&mut view, &mut shell);
    let press = |view: &mut Offscreen, shell: &mut Shell, name: &str| {
        let found = shell.controls.ui.nodes().iter().find(|node| node.name == name).expect("drawn").rect;
        let (x, y) = (found.x + found.w * 0.5, found.y + found.h * 0.5);
        shell.event(Event::PointerMove { x, y });
        shell.event(Event::press(x, y));
        shell.event(Event::release(x, y));
        frame(view, shell);
    };

    press(&mut view, &mut shell, "Password");
    press(&mut view, &mut shell, "Animated?");
    assert_eq!(shell.widgets.told, [changed("1"), changed("[0]")]);
    press(&mut view, &mut shell, "Products");
    press(&mut view, &mut shell, "Editor");
    assert_eq!(shell.widgets.told[2..], [Payload::Component { action: "press", value: "[0,0]".into() }]);

    let rows = shell.controls.ui.nodes().iter().find(|node| node.name == "Rows").expect("drawn").rect;
    let (x, y) = (rows.x + 20.0, rows.y + rows.h * 0.5);
    shell.event(Event::PointerMove { x, y });
    frame(&mut view, &mut shell);
    shot(&view, "components-unscrolled");
    let before = view.pixels().unwrap();
    assert!(shell.event(Event::Wheel { x, y, delta: 3.0 }), "the rows take the wheel");
    frame(&mut view, &mut shell);
    shot(&view, "components-scrolled");
    assert_ne!(before, view.pixels().unwrap());
}

/// What opens over the window tells what was chosen, and goes with whatever
/// opened it.
#[test]
fn a_popup_component_tells_the_choice_and_goes_with_its_node() {
    use crate::features::extensions::ui::*;
    use loog_extension_host::components::Component;
    let node = |id: u64, parent: Option<u64>, component: Option<(&str, &str)>| FlatNode {
        node: id,
        parent,
        attachment: match parent {
            Some(_) => Attachment::Detached,
            None => Attachment::Relative { target: "window.overlays".into(), relation: Relation::Append, order: 0 },
        },
        properties: Properties {
            id: format!("n{id}").into(),
            kind: Kind::Column,
            text: None,
            icon: None,
            foreground: None,
            background: None,
            width: Some(360.0),
            height: parent.map(|_| match id { 3 => 72.0, 11 => 200.0, _ => 32.0 }),
            padding: 12.0 * f32::from(u8::from(parent.is_none())),
            gap: 12.0,
            visible: true,
            label: None,
            cursor: None,
            style: Style::default(),
            control: None,
            component: component.map(|(name, props)| std::sync::Arc::new(Component::parse(name, props).unwrap())),
            list: Listing::default(),
        },
        motion: Default::default(),
    };
    let items = r#"[{"kind":"item","text":"Copy"},{"kind":"sub","text":"More","items":[{"kind":"item","text":"Deeper"}]}]"#;
    let dropdown = format!(r#"{{"text":"Open menu","items":{items}}}"#);
    let context = format!(r#"{{"text":"Right-click here","items":{items}}}"#);
    let model = |nodes| {
        let mut model = Model::default();
        model.begin_session(1);
        model.replace(1, "test.popups".into(), 1, nodes);
        model.roots()
    };
    let whole = vec![
        node(1, None, None),
        node(2, Some(1), Some(("dropdown", &dropdown))),
        node(3, Some(1), Some(("context-menu", &context))),
        node(4, Some(1), Some(("dialog", r#"{"text":"Dialog","title":"Edit","lines":["a"],"actions":["Save"]}"#))),
        node(5, Some(1), Some(("toast", r#"{"text":"Toast","message":"Saved","action":"Undo"}"#))),
    ];
    let pressed = |value: &str| Payload::Component { action: "press", value: value.into() };

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.widgets.roots = model(whole);
    frame(&mut view, &mut shell);
    let at = |shell: &Shell, name: &str| {
        let found = shell.controls.ui.nodes().iter().rev().find(|node| node.name == name);
        let r = found.unwrap_or_else(|| panic!("{name} is not drawn")).rect;
        (r.x + r.w * 0.5, r.y + r.h * 0.5)
    };
    let press = |view: &mut Offscreen, shell: &mut Shell, (x, y): (f32, f32), button: Button| {
        shell.event(Event::PointerMove { x, y });
        shell.event(Event::PointerDown { x, y, button, mods: Modifiers::default(), clicks: 1 });
        shell.event(Event::PointerUp { x, y, button });
        frame(view, shell);
    };
    macro_rules! click {
        ($name:expr) => {{
            let place = at(&shell, $name);
            press(&mut view, &mut shell, place, Button::Primary);
        }};
    }

    click!("Open menu");
    click!("Copy");
    let target = at(&shell, "Right-click here");
    press(&mut view, &mut shell, target, Button::Secondary);
    shot(&view, "components-menu");
    click!("Copy");
    assert_eq!(shell.widgets.told, [pressed(r#""Copy""#), pressed(r#""Copy""#)]);

    click!("Dialog");
    shot(&view, "components-dialog");
    click!("Save");
    assert_eq!(shell.widgets.told[2..], [pressed("0")]);

    click!("Toast");
    shot(&view, "components-toast");
    click!("Undo");
    assert_eq!(shell.widgets.told[3..], [Payload::Component { action: "action", value: "null".into() }]);

    // The other panels, each opened and closed in turn.
    shell.widgets.roots = model(vec![
        node(1, None, None),
        node(6, Some(1), Some(("alert-dialog", r#"{"text":"Alert","title":"Delete?","action":"Delete","destructive":true}"#))),
        node(7, Some(1), Some(("sheet", r#"{"text":"Sheet","title":"Details","side":"right","lines":["Three files"],"actions":["Done"]}"#))),
        node(8, Some(1), Some(("drawer", r#"{"text":"Drawer","title":"Drag me down"}"#))),
        node(9, Some(1), Some(("popover", r#"{"text":"Popover","lines":["Beside its button"],"actions":["Got it"]}"#))),
        node(10, Some(1), Some(("menubar", r#"{"menus":[{"text":"File","items":[{"kind":"item","text":"New File"}]}]}"#))),
    ]);
    frame(&mut view, &mut shell);
    shell.widgets.told.clear();
    let escape = |view: &mut Offscreen, shell: &mut Shell| {
        shell.event(Event::Key { key: Key::Escape, mods: Modifiers::default() });
        frame(view, shell);
    };
    click!("Alert");
    shot(&view, "components-alert");
    click!("Delete");
    click!("Sheet");
    shot(&view, "components-sheet");
    click!("Done");
    click!("Drawer");
    shot(&view, "components-drawer");
    escape(&mut view, &mut shell);
    click!("Popover");
    shot(&view, "components-popover");
    click!("Got it");
    click!("File");
    click!("New File");
    assert_eq!(shell.widgets.told, [pressed("1"), pressed("0"), pressed("0"), pressed(r#"[0,"New File"]"#)]);

    shell.widgets.roots = model(vec![
        node(1, None, None),
        node(11, Some(1), Some(("data-table", r#"{"head":["Name","Status","Time"],"rows":[{"cells":["build","Passed","12 s"]}],"actions":[{"kind":"item","text":"Open log"}]}"#))),
    ]);
    frame(&mut view, &mut shell);
    shell.widgets.told.clear();
    click!("Choose build");
    click!("Actions for build");
    click!("Open log");
    assert_eq!(
        shell.widgets.told,
        [Payload::Component { action: "change", value: "[0]".into() }, pressed(r#"[0,"Open log"]"#)]
    );

    // Its node taken away, an open dialog goes and lets the window be used.
    shell.widgets.roots = model(vec![node(1, None, None), node(4, Some(1), Some(("dialog", r#"{"text":"Dialog","title":"Edit"}"#)))]);
    frame(&mut view, &mut shell);
    click!("Dialog");
    shell.widgets.roots = model(vec![node(1, None, None)]);
    frame(&mut view, &mut shell);
    assert!(!shell.controls.listing(Event::PointerMove { x: 1.0, y: 1.0 }));
}

/// Conversations and an agent's work tell what was asked of them.
#[test]
fn an_agent_component_tells_what_was_asked_of_it() {
    use crate::features::extensions::ui::*;
    use loog_extension_host::components::Component;
    let node = |id: u64, parent: Option<u64>, component: Option<(&str, &str)>| FlatNode {
        node: id,
        parent,
        attachment: match parent {
            Some(_) => Attachment::Detached,
            None => Attachment::Relative { target: "window.overlays".into(), relation: Relation::Append, order: 0 },
        },
        properties: Properties {
            id: format!("n{id}").into(),
            kind: Kind::Column,
            text: None,
            icon: None,
            foreground: None,
            background: None,
            width: Some(440.0),
            height: None,
            padding: 12.0 * f32::from(u8::from(parent.is_none())),
            gap: 12.0,
            visible: true,
            label: None,
            cursor: None,
            style: Style::default(),
            control: None,
            component: component.map(|(name, props)| std::sync::Arc::new(Component::parse(name, props).unwrap())),
            list: Listing::default(),
        },
        motion: Default::default(),
    };
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    let mut model = Model::default();
    model.begin_session(1);
    model.replace(1, "test.agent".into(), 1, vec![
        node(1, None, None),
        node(2, Some(1), Some(("file-tree", r#"{"entries":[{"name":"src","children":[{"name":"main.rs"}]}]}"#))),
        node(3, Some(1), Some(("confirmation", r#"{"title":"Run it?"}"#))),
        node(4, Some(1), Some(("model-selector", r#"{"models":["Small","Large"],"efforts":["Low"]}"#))),
        node(5, Some(1), Some(("prompt-input", r#"{"files":["a.png"],"models":["Other"],"efforts":["Low"]}"#))),
    ]);
    shell.widgets.roots = model.roots();
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    macro_rules! click {
        ($name:expr) => {{
            let found = shell.controls.ui.nodes().iter().rev().find(|node| node.name == $name);
            let r = found.unwrap_or_else(|| panic!("{} is not drawn", $name)).rect;
            let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
            shell.event(Event::PointerMove { x, y });
            shell.event(Event::press(x, y));
            shell.event(Event::release(x, y));
            frame(&mut view, &mut shell);
        }};
    }
    let told = |action, value: &str| Payload::Component { action, value: value.into() };

    click!("main.rs");
    click!("Approve");
    click!("Model: Small");
    click!("Large");
    click!("Remove a.png");
    shot(&view, "components-agent");
    assert_eq!(shell.widgets.told, [
        told("change", r#""src/main.rs""#),
        told("press", "true"),
        told("change", "[1,0]"),
        told("remove", "0"),
    ]);
}

#[test]
fn an_extension_captures_typing_and_writes_text_and_selections() {
    use crate::features::extensions::input::Write;
    use loog_extension_host::{
        WriteAction, WriteCaret, WriteChange, WriteEdit, WriteGroup, WriteRange,
    };
    let folder = Folder::new("extension-input");
    let mut shell = shell();
    shell.open_path(folder.0.join("notes.txt"), OpenMode::Permanent);
    let file = shell.workspace.active_document().unwrap();
    let text = |shell: &Shell| shell.workspace.active_editor().unwrap().buffer().text().to_owned();

    // A clipboard chord a rule gives the extension is its key, not a paste;
    // one it leaves alone still pastes.
    let claim = |shell: &mut Shell, key| {
        loog_render::App::claims_chord(shell, Key::Char(key), Modifiers { ctrl: true, ..Default::default() })
    };
    let rules = r#"{"rules":[{"scope":"input_mode","when":"input_mode.owner == 'a.b'","bind":{"ctrl+v":{"do":"extension.key","with":"a.b.chord"}}}]}"#;
    let layer = crate::features::keys::load::load_contributed(rules, "a.b.layer", "A", &crate::features::keys::focus_path::VOCABULARY).unwrap();
    assert!(layer.problems.is_empty(), "{:?}", layer.problems);
    crate::features::keys::active::set_contributed(vec![layer.layer]);
    assert!(!claim(&mut shell, 'V'), "outside the mode Ctrl+V pastes");
    shell.input_mode = Some(("a.b".into(), "normal".into()));
    assert!(claim(&mut shell, 'V'));
    assert!(!claim(&mut shell, 'C'));
    crate::features::keys::active::set_contributed(Vec::new());
    shell.input_capture = Some("a.b.keys".into());
    shell.event(Event::Text('j'));
    chord(&mut shell, Key::Enter, false, false);
    assert_eq!(text(&shell), "one\ntwo\n");
    // Nor can it answer a key of a document it cannot read: the editor types it.
    let limit = std::mem::replace(&mut shell.settings.language_features.max_document_bytes, 1);
    shell.event(Event::Text('j'));
    assert_eq!(text(&shell), "jone\ntwo\n");
    shell.settings.language_features.max_document_bytes = limit;
    shell.edit(|editor| editor.undo());
    shell.input_capture = None;

    let write = |shell: &mut Shell, action| {
        let document = &shell.workspace.core.documents[&file];
        let write = Write {
            extension: "a.b".into(),
            generation: 1,
            ticket: 1,
            file,
            incarnation: document.incarnation,
            version: document.buffer.version(),
            action,
        };
        shell.apply_writes(vec![write]);
    };
    let change = |range: (u64, u64), new: &str, caret: (u64, u64), group| {
        WriteAction::Change(WriteChange {
            edits: vec![WriteEdit {
                range: WriteRange { start: range.0, end: range.1 },
                text: new.into(),
            }],
            selections: vec![WriteCaret {
                range: WriteRange { start: caret.0, end: caret.1 },
                reversed: false,
            }],
            group,
            reveal: None,
        })
    };
    // A copy waits for the frame that hands it to the window, and a read for the window.
    write(&mut shell, WriteAction::Copy("held".into()));
    assert_eq!(shell.copied.take().as_deref(), Some("held"));
    write(&mut shell, WriteAction::ReadClipboard);
    assert_eq!(shell.clipboard_wanted.len(), 1);
    loog_render::App::clipboard_read(&mut shell, "pasted");
    assert!(shell.clipboard_wanted.is_empty());
    write(&mut shell, change((0, 3), "first", (0, 5), Some(WriteGroup::Open)));
    assert_eq!(text(&shell), "first\ntwo\n");
    assert_eq!(shell.workspace.active_editor().unwrap().selection(), Some(0..5));
    // Typing inside the open step belongs to it.
    shell.event(Event::Text('1'));
    write(&mut shell, change((1, 1), "!", (2, 2), Some(WriteGroup::Close)));
    assert_eq!(text(&shell), "1!\ntwo\n");
    write(&mut shell, WriteAction::Undo);
    assert_eq!(text(&shell), "one\ntwo\n");
    write(&mut shell, WriteAction::Redo);
    assert_eq!(text(&shell), "1!\ntwo\n");

    // A range outside the text changes nothing, and neither does an old version.
    write(&mut shell, change((0, 99), "", (0, 0), None));
    let stale = Write {
        extension: "a.b".into(),
        generation: 1,
        ticket: 2,
        file,
        incarnation: shell.workspace.core.documents[&file].incarnation,
        version: 0,
        action: WriteAction::Undo,
    };
    shell.apply_writes(vec![stale]);
    assert_eq!(text(&shell), "1!\ntwo\n");

    // Marks show until the text changes, and saving is the application's own.
    let pane = shell.workspace.active_pane();
    write(&mut shell, WriteAction::Highlight(vec![WriteRange { start: 0, end: 2 }]));
    assert_eq!(shell.highlights(pane), [0..2]);
    write(&mut shell, WriteAction::Save);
    assert_eq!(std::fs::read_to_string(folder.0.join("notes.txt")).unwrap(), "1!\ntwo\n");
    write(&mut shell, change((0, 0), "x", (1, 1), None));
    assert!(shell.highlights(pane).is_empty());
    write(&mut shell, WriteAction::Undo);

    // The step an extension left open ends when it stops owning input.
    write(&mut shell, change((0, 0), "a", (1, 1), Some(WriteGroup::Open)));
    shell.input_mode = None;
    shell.apply_writes(Vec::new());
    let pane = shell.workspace.active_pane();
    assert!(!shell.workspace.editor_mut(pane).unwrap().in_group());

    // An extension has a file opened only when it is open or in one of the folders.
    let outside = Folder::new("extension-outside");
    let unseen = outside.0.join("notes.txt").display().to_string();
    assert!(shell.openable(&unseen).is_none());
    assert!(shell.openable(&folder.0.join("notes.txt").display().to_string()).is_some());

    // `:q!` drops the changes with the tab.
    write(&mut shell, WriteAction::DiscardAndClose);
    assert_ne!(shell.workspace.active_document(), Some(file));
}

/// What an extension's key rules reach outside text: the tree, the open tabs and
/// the way back, with no extension loaded.
#[test]
fn keys_move_about_the_window_outside_text() {
    use crate::features::keys::actions::Action as A;
    let folder = Folder::new("navigate");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.open_path(folder.0.join("notes.txt"), OpenMode::Permanent);
    frame(&mut view, &mut shell);

    assert_eq!(shell.navigating(), None, "text takes what is typed");
    shell.run(Command::Do(A::FocusLeft));
    assert!(shell.focus == Focus::Tree, "the tree is left of the only pane");
    assert_eq!(shell.navigating(), Some("side"));
    shell.run(Command::Do(A::NavigateFirst));
    let first = shell.explorer.selected.clone();
    shell.run(Command::Do(A::NavigateDown));
    assert_ne!(shell.explorer.selected, first);
    frame(&mut view, &mut shell);
    shell.run(Command::Do(A::FocusRight));
    assert!(shell.focus == Focus::Text);

    shell.run(Command::Do(A::ShowOpenTabs));
    assert!(shell.palette.is_some());
    assert_eq!(shell.navigating(), None, "a list that is typed into takes what is typed");
}

#[test]
fn moving_about_a_question_does_not_answer_it() {
    use crate::features::keys::actions::Action as A;
    let mut shell = shell();
    shell.dialog = Some(Dialog::new(String::new(), String::new(), Vec::new(), 0));
    assert_eq!(shell.navigating(), Some("over"));
    shell.run(Command::Do(A::NavigateDown));
    shell.run(Command::Do(A::FocusLeft));
    assert!(shell.dialog.is_some());
}

#[test]
fn code_commands_go_places_and_back_select_list_and_fill_snippets() {
    let folder = Folder::new("code-commands");
    let main = folder.0.join("src/main.rs");
    let mut shell = shell();
    let services = crate::ui::services::Services::offline();
    services.language().set_external(std::sync::Arc::new(Fake(main.clone())));
    shell.language.services = Some(services);
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(main, OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let run = |shell: &mut Shell, action: Action| {
        shell.run(Command::Do(action));
        shell.event(Event::Tick);
        shell.event(Event::Tick);
    };
    let cursor = |shell: &Shell| shell.workspace.active_editor().unwrap().cursor();
    let selected = |shell: &Shell| shell.workspace.active_editor().unwrap().selected_text().map(str::to_owned);
    let text = |shell: &Shell| shell.workspace.active_editor().unwrap().buffer().text().to_owned();

    // To a line, to what a server names, and back the way it came.
    run(&mut shell, Action::GoToLine);
    for typed in "3:9".chars() {
        shell.event(Event::Text(typed));
    }
    chord(&mut shell, Key::Enter, false, false);
    let start = cursor(&shell);
    assert_eq!(text(&shell)[start..].split(' ').next(), Some("answer"));
    run(&mut shell, Action::GoToDeclaration);
    assert_eq!(selected(&shell).as_deref(), Some("main"));
    run(&mut shell, Action::GoBack);
    assert_eq!(cursor(&shell), start);
    run(&mut shell, Action::GoForward);
    assert_ne!(cursor(&shell), start);
    run(&mut shell, Action::GoBack);

    run(&mut shell, Action::SelectLargerSyntaxNode);
    assert_eq!(selected(&shell).as_deref(), Some("answer"));
    run(&mut shell, Action::SelectLargerSyntaxNode);
    assert_eq!(selected(&shell).as_deref(), Some("let answer = 42"));
    run(&mut shell, Action::SelectSmallerSyntaxNode);
    assert_eq!(selected(&shell).as_deref(), Some("answer"));

    run(&mut shell, Action::PeekDefinition);
    assert!(shell.peek_shown());
    frame(&mut view, &mut shell);
    shot(&view, "peek");
    run(&mut shell, Action::ClosePeek);
    assert!(!shell.peek_shown());
    run(&mut shell, Action::ShowSignatureHelp);
    assert!(shell.signature_shown());
    run(&mut shell, Action::NextSignature);
    frame(&mut view, &mut shell);
    shot(&view, "signature");
    chord(&mut shell, Key::Escape, false, false);

    run(&mut shell, Action::ShowCallHierarchy);
    assert!(shell.picker_open());
    chord(&mut shell, Key::Escape, false, false);
    run(&mut shell, Action::ShowCodeLenses);
    assert!(shell.picker_open());
    chord(&mut shell, Key::Escape, false, false);
    run(&mut shell, Action::ToggleProjectSymbols);
    for typed in "main".chars() {
        shell.event(Event::Text(typed));
    }
    shell.event(Event::Tick);
    assert!(shell.picker_open());
    chord(&mut shell, Key::Enter, false, false);
    assert!(!shell.picker_open());

    run(&mut shell, Action::SelectLargerSyntaxNode);
    run(&mut shell, Action::FormatSelections);
    assert!(text(&shell).contains("// ranged\n"), "{}", text(&shell));

    // Two stops and a mirror: Tab goes on and copies what was typed.
    let pane = shell.workspace.active_pane();
    let at = text(&shell).len();
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(at));
    shell.focus = Focus::Text;
    for typed in "a=b;a".chars() {
        shell.edit(|editor| {
            let caret = editor.cursor();
            let _ = editor.replace(caret..caret, &typed.to_string(), loog_editor_core::text::EditKind::Other);
        });
    }
    let stop = |ranges: &[std::ops::Range<usize>]| super::code_commands::Stop {
        ranges: ranges.iter().map(|r| at + r.start..at + r.end).collect(),
        choices: Vec::new(),
        transforms: vec![None; ranges.len()],
    };
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::spanning(at, at + 1));
    shell.start_snippet(vec![stop(&[0..1, 4..5]), stop(&[2..3]), stop(&[5..5])]);
    shell.event(Event::Text('x'));
    shell.event(Event::Text('y'));
    chord(&mut shell, Key::Tab, false, false);
    assert!(text(&shell).ends_with("xy=b;xy"), "{}", text(&shell));
    assert_eq!(selected(&shell).as_deref(), Some("b"));
    chord(&mut shell, Key::Tab, false, false);
    assert_eq!(cursor(&shell), text(&shell).len());
}

#[test]
fn line_commands_and_closed_tabs_behave_as_vs_code_has_them() {
    let folder = Folder::new("vscode-commands");
    let main = folder.0.join("src/main.rs");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(main.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let text = |shell: &Shell| shell.workspace.active_editor().unwrap().buffer().text().to_owned();
    let selected = |shell: &Shell| shell.workspace.active_editor().unwrap().selected_text().map(str::to_owned);
    let caret = |shell: &mut Shell, at: usize| {
        let pane = shell.workspace.active_pane();
        shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(at));
    };
    let run = |shell: &mut Shell, action: Action| shell.run(Command::Do(action));

    // On blank space there is no word to look for, and the command still ends.
    let at = text(&shell).find("    let").unwrap() + 1;
    caret(&mut shell, at);
    run(&mut shell, Action::SelectAllOccurrences);

    let at = text(&shell).find("answer").unwrap() + 1;
    caret(&mut shell, at);
    run(&mut shell, Action::SelectAllOccurrences);
    let pane = shell.workspace.active_pane();
    assert_eq!(shell.workspace.editor(pane).unwrap().selections().len(), 2);
    chord(&mut shell, Key::Escape, false, false);

    caret(&mut shell, 0);
    run(&mut shell, Action::SelectLine);
    assert_eq!(selected(&shell).as_deref(), Some("//! 示例 😀\n"));
    run(&mut shell, Action::SelectLine);
    assert_eq!(selected(&shell).as_deref(), Some("//! 示例 😀\nfn main() {\n"));

    caret(&mut shell, 0);
    run(&mut shell, Action::InsertLineAbove);
    assert!(text(&shell).starts_with("\n//!"), "{}", text(&shell));
    run(&mut shell, Action::Undo);
    run(&mut shell, Action::InsertLineBelow);
    assert!(text(&shell).starts_with("//! 示例 😀\n\nfn"), "{}", text(&shell));
    run(&mut shell, Action::Undo);

    let at = text(&shell).find("main").unwrap();
    caret(&mut shell, at);
    run(&mut shell, Action::IndentLines);
    assert!(text(&shell).lines().any(|line| line.starts_with(' ') && line.trim_start().starts_with("fn main")), "{}", text(&shell));
    assert_eq!(selected(&shell), None);
    run(&mut shell, Action::OutdentLines);
    assert!(text(&shell).contains("\nfn main"));

    run(&mut shell, Action::CloseAllPanesItems);
    if shell.dialog.is_some() {
        let discard = shell.dialog.as_ref().unwrap().buttons[1].1.clone();
        shell.run(discard);
    }
    assert!(shell.workspace.active_path().is_none());
    run(&mut shell, Action::ReopenClosedItem);
    frame(&mut view, &mut shell);
    assert_eq!(shell.workspace.active_path(), Some(main.as_path()));
}

#[test]
fn what_the_servers_add_unasked_shows_and_follows_the_text() {
    let folder = Folder::new("ambient");
    let main = folder.0.join("src/main.rs");
    let mut shell = shell();
    shell.settings.language_features.inlay_hints = true;
    let services = crate::ui::services::Services::offline();
    let language = services.language();
    language.set_external(std::sync::Arc::new(Fake(main.clone())));
    shell.language.services = Some(services);
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(main, OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    let file = shell.workspace.pane_document(pane).unwrap();
    let text = shell.workspace.core.documents[&file].buffer.text_snapshot();
    let at = text.find("answer").unwrap();
    frame(&mut view, &mut shell);
    let plain = shell.point_of(pane, at + "answer".len() + 2).unwrap();

    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(at + 2));
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while shell.bulb_line(pane).is_none() || shell.tinted(pane).len() != 2 || shell.blocks(pane).iter().all(|b| b.0 != 2) {
        shell.serve();
        frame(&mut view, &mut shell);
        shell.event(Event::Tick);
        assert!(Instant::now() < limit, "nothing was asked: {:?} {:?}", shell.bulb_line(pane), shell.tinted(pane));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    frame(&mut view, &mut shell);
    shot(&view, "ambient");

    // What stands past a hint is drawn further along, and a click there still
    // finds it.
    let hinted = shell.point_of(pane, at + "answer".len() + 2).unwrap();
    assert!(hinted.0 > plain.0, "{hinted:?} {plain:?}");
    let area = shell.view_of(pane).unwrap();
    let map = shell.display_map(pane).unwrap();
    let buffer = shell.workspace.editor(pane).unwrap().buffer();
    let found = shell.code.offset_at(buffer, &map, area, hinted.0 + 1.0, hinted.1 + 2.0);
    assert_eq!(found, at + "answer".len() + 2);

    // The colours of a server are drawn over the syntax tree's.
    let document = &shell.workspace.core.documents[&file];
    let class = crate::features::highlighting::HighlightId::FUNCTION;
    language.publish_highlights(
        7,
        document.meta.resource.clone(),
        document.stamp(file),
        text.len(),
        vec![crate::features::syntax::TokenSpan { range: at..at + 6, class: Some(class) }],
    );
    shell.highlighter = Some(crate::infrastructure::syntax_worker::Worker::new(|_| {}));
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while !shell.spans(pane, &map, &[], 0.0).iter().any(|span| span.range == (at..at + 6) && span.class == Some(class)) {
        assert!(Instant::now() < limit, "the server's colour never showed");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    // What an entry brings along is asked for before it is taken.
    let end = text.find("42;").unwrap() + 3;
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(end));
    chord(&mut shell, Key::Enter, false, false);
    shell.event(Event::Text('a'));
    for _ in 0..3 {
        shell.event(Event::Tick);
        frame(&mut view, &mut shell);
    }
    chord(&mut shell, Key::Enter, false, false);
    let after = shell.workspace.active_editor().unwrap().buffer().text().to_owned();
    assert!(after.starts_with("use fake::answer;\n"), "{after}");

    // Renaming asks the server what there is to rename.
    shell.run(Command::Do(Action::Rename));
    shell.event(Event::Tick);
    frame(&mut view, &mut shell);
    assert!(shell.picker_open());
}

#[test]
fn with_ctrl_held_a_path_or_a_defined_word_is_a_link() {
    let folder = Folder::new("links");
    let main = folder.0.join("src/main.rs");
    let mut shell = shell();
    let services = crate::ui::services::Services::offline();
    services.language().set_external(std::sync::Arc::new(Fake(main.clone())));
    shell.language.services = Some(services);
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(main.clone(), OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    let note = "// see ./main.rs:1:4\n";
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(0));
    for c in note.chars() {
        match c {
            '\n' => chord(&mut shell, Key::Enter, false, false),
            c => {
                shell.event(Event::Text(c));
            }
        }
    }
    shell.close_completion();
    frame(&mut view, &mut shell);
    let file = shell.workspace.pane_document(pane).unwrap();
    let text = shell.workspace.core.documents[&file].buffer.text_snapshot();
    let path = text.find("./main.rs").unwrap() + 2;
    let word = text.find("answer").unwrap();
    let over = |shell: &mut Shell, at: usize| {
        let (x, y) = shell.point_of(pane, at).unwrap();
        shell.event(Event::PointerMove { x: x + 1.0, y: y + 2.0 });
    };
    over(&mut shell, path + 1);
    assert_eq!(shell.link_in(pane), None);
    shell.ctrl_held = true;
    over(&mut shell, path + 5);
    let shown = shell.link_in(pane).unwrap();
    assert_eq!(&text[shown], "./main.rs:1:4");
    over(&mut shell, word + 1);
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while shell.link_in(pane).is_none() {
        shell.serve();
        shell.event(Event::Tick);
        assert!(Instant::now() < limit, "no definition");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(&text[shell.link_in(pane).unwrap()], "answer");
    frame(&mut view, &mut shell);
    shot(&view, "link");
    shell.follow_link(pane, path + 5);
    assert_eq!(shell.workspace.editor(pane).unwrap().cursor(), 3);
}

#[test]
fn changed_lines_show_beside_the_text_open_their_change_and_are_blamed() {
    let folder = Folder::new("gutter");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    };
    let notes = folder.0.join("notes.txt");
    std::fs::write(&notes, "one\ntwo\nthree\nfour\nfive\n").unwrap();
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["config", "core.autocrlf", "false"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first words"]);
    std::fs::write(&notes, "one\nTWO\nthree\nfour\nfive\n").unwrap();

    let mut shell = shell();
    shell.settings.git_inline_blame = true;
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    shell.open_path(notes.clone(), OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    let wait = |shell: &mut Shell, view: &mut Offscreen, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        loop {
            shell.event(Event::Woken);
            shell.serve();
            frame(view, shell);
            if done(shell) {
                break;
            }
            assert!(Instant::now() < limit, "git did not answer: {:?} {:?} {:?} {:?} {:?}", shell.git.error, shell.workspace.active_path(), shell.git.snapshot.as_ref().map(|s| (&s.bases, s.repositories.len())), shell.code.blame, shell.code.changes.is_some());
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut shell, &mut view, &|shell| shell.code.changes.is_some() && shell.code.blame.is_some());
    assert!(shell.code.blame.as_ref().unwrap().1.contains("first words"));
    // The bar of line two is at the right edge of the gutter.
    let (x, y) = shell.point_of(pane, 4).unwrap();
    let editor = shell.workspace.editor(pane).unwrap();
    let edge = shell.view_of(pane).unwrap().area.x + shell.code.gutter(editor.buffer());
    assert!(edge < x);
    shell.event(Event::press(edge - 1.0, y + 4.0));
    shell.event(Event::release(edge - 1.0, y + 4.0));
    wait(&mut shell, &mut view, &|shell| shell.hits.rect_of(&Hit::GitPeek(git_gutter::PeekHit::Discard)).is_some());
    frame(&mut view, &mut shell);
    shot(&view, "peek");
    click(&mut shell, Hit::GitPeek(git_gutter::PeekHit::Discard));
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::DialogButton(0));
    wait(&mut shell, &mut view, &|_| std::fs::read_to_string(&notes).unwrap() == "one\ntwo\nthree\nfour\nfive\n");
}

/// A repository with `files` committed, each holding the line "one".
fn committed(folder: &Folder, files: &[&str]) {
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    };
    for name in files {
        std::fs::write(folder.0.join(name), "one\n").unwrap();
    }
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["config", "core.autocrlf", "false"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
}

/// Draws and looks at what has arrived until `done`.
fn until(shell: &mut Shell, view: &mut Offscreen, what: &str, done: &dyn Fn(&Shell) -> bool) {
    let limit = Instant::now() + std::time::Duration::from_secs(20);
    loop {
        shell.event(Event::Woken);
        frame(view, shell);
        if done(shell) {
            return;
        }
        assert!(Instant::now() < limit, "git did not show {what}: {:?}", shell.git.error);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn an_unsaved_edit_is_marked_and_shows_what_was_committed() {
    let folder = Folder::new("unsaved-mark");
    committed(&folder, &["a.txt"]);
    let notes = folder.0.join("a.txt");
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    shell.open_path(notes.clone(), OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    until(&mut shell, &mut view, "the committed text", &|s| s.git.snapshot.as_ref().is_some_and(|s| !s.bases.is_empty()));

    shell.focus = Focus::Text;
    shell.event(Event::Text('x'));
    frame(&mut view, &mut shell);
    // Marked in the frame that shows the typing, with nothing saved.
    let marked = |s: &Shell| s.code.changes.as_ref().and_then(|(all, path)| all.get(path).cloned()).unwrap_or_default();
    assert_eq!(marked(&shell).keys().copied().collect::<Vec<_>>(), [1]);
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "one\n");

    let (_, y) = shell.point_of(pane, 0).unwrap();
    let editor = shell.workspace.editor(pane).unwrap();
    let edge = shell.view_of(pane).unwrap().area.x + shell.code.gutter(editor.buffer());
    shell.event(Event::press(edge - 1.0, y + 4.0));
    shell.event(Event::release(edge - 1.0, y + 4.0));
    until(&mut shell, &mut view, "the change", &|s| s.hits.rect_of(&Hit::GitPeek(git_gutter::PeekHit::Discard)).is_some());
    frame(&mut view, &mut shell);
    shot(&view, "peek-unsaved");
}

#[test]
fn a_fold_arrow_and_the_change_bar_beside_it_each_answer_for_themselves() {
    let folder = Folder::new("fold-beside-bar");
    committed(&folder, &["a.txt"]);
    let notes = folder.0.join("a.txt");
    // The first line is changed, and heads a block.
    std::fs::write(&notes, "top\n    one\n    two\nend\n").unwrap();
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    shell.open_path(notes, OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    until(&mut shell, &mut view, "the marks", &|s| s.code.changes.as_ref().is_some_and(|(all, path)| !all[path].is_empty()));

    let (_, top) = shell.point_of(pane, 0).unwrap();
    let editor = shell.workspace.editor(pane).unwrap();
    let edge = shell.view_of(pane).unwrap().area.x + shell.code.gutter(editor.buffer());
    let (arrow, bar, y) = (edge - 13.0, edge - 2.0, top + 4.0);
    // What is drawn where the first line's arrow goes.
    let middle = top + shell.code.line_height * 0.5;
    let drawn = |view: &Offscreen| {
        let pixels = view.pixels().unwrap();
        let (left, upper) = ((edge - 18.0) as usize, (middle - 5.0) as usize);
        (upper..upper + 10).flat_map(|row| pixels[(row * WIDTH as usize + left) * 4..][..9 * 4].to_vec()).collect::<Vec<_>>()
    };
    let bare = drawn(&view);

    // Over the arrow it shows, and the bar stays as it was.
    shell.event(Event::PointerMove { x: arrow, y });
    frame(&mut view, &mut shell);
    assert!(shell.on_fold_arrow(pane, arrow, y));
    assert!(shell.code.lit_changes.is_empty(), "the bar lit for the arrow");
    assert_ne!(drawn(&view), bare, "no arrow on the changed line");
    shot(&view, "fold-arrow-pointed");
    // Crossing to the bar asks to be drawn again.
    assert!(shell.event(Event::PointerMove { x: bar, y }));
    frame(&mut view, &mut shell);
    assert!(!shell.on_fold_arrow(pane, bar, y));
    assert!(!shell.code.lit_changes.is_empty());
    shot(&view, "fold-bar-pointed");

    // A changed line's number, and the room before its bar, are not the bar.
    let (_, second) = shell.point_of(pane, 4).unwrap();
    for x in [edge - 30.0, edge - 5.0] {
        shell.event(Event::press(x, second + 4.0));
        shell.event(Event::release(x, second + 4.0));
        frame(&mut view, &mut shell);
        assert!(!shell.peeking(), "opened from {} left of the gutter's end", edge - x);
    }
    // And a press on the arrow and on the bar does only its own.
    let shown = shell.display_map(pane).unwrap().len();
    shell.event(Event::press(arrow, y));
    shell.event(Event::release(arrow, y));
    frame(&mut view, &mut shell);
    assert_eq!(shell.display_map(pane).unwrap().len(), shown - 2);
    assert!(shell.hits.rect_of(&Hit::GitPeek(git_gutter::PeekHit::Close)).is_none());
    // The far half of the lit bar, past the gutter, is the bar too.
    shell.event(Event::press(edge + 2.0, y));
    shell.event(Event::release(edge + 2.0, y));
    until(&mut shell, &mut view, "the change", &|s| s.hits.rect_of(&Hit::GitPeek(git_gutter::PeekHit::Close)).is_some());
    assert_eq!(shell.display_map(pane).unwrap().len(), shown - 2);
}

#[test]
fn each_repository_keeps_its_own_and_is_picked_by_tab_or_list() {
    let (first, second) = (Folder::new("repo-a"), Folder::new("repo-b"));
    committed(&first, &["a.txt"]);
    committed(&second, &["b.txt", "c.txt"]);
    let (a, b) = (first.0.join("a.txt"), second.0.join("b.txt"));
    for path in [&a, &b, &second.0.join("c.txt")] {
        std::fs::write(path, "two\n").unwrap();
    }

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(first.0.clone(), OpenMode::Permanent);
    shell.add_folder(second.0.clone());
    shell.open_path(a.clone(), OpenMode::Permanent);
    let changes = |count: usize| move |s: &Shell| s.git.repositories().len() == 2 && s.git.entries.len() == count;
    until(&mut shell, &mut view, "the first repository", &changes(1));
    chord(&mut shell, Key::Char('G'), true, true);
    shell.git.message.set("for a");

    shell.open_path(b.clone(), OpenMode::Permanent);
    until(&mut shell, &mut view, "the file's repository", &changes(2));
    assert_eq!(shell.git.message.text(), "");
    shell.git.message.set("for b");
    until(&mut shell, &mut view, "its changed line", &|s| s.code.changes.as_ref().is_some_and(|(all, path)| !all[path].is_empty()));
    frame(&mut view, &mut shell);
    shot(&view, "repositories");

    // A repository chosen from the menu holds until another tab is gone to.
    let head = shell.hits.rect_of(&Hit::Repositories).unwrap();
    click(&mut shell, Hit::Repositories);
    let list = shell.popup.as_ref().expect("the repositories").area(shell.window);
    assert!(list.y >= head.y + head.h, "the list {list:?} covers {head:?}");
    frame(&mut view, &mut shell);
    shot(&view, "repositories-menu");
    click(&mut shell, Hit::MenuRow(0));
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert_eq!((shell.git.entries.len(), shell.git.message.text()), (1, "for a"));

    // Asked about one repository, answered while another is shown.
    shell.git_act(git_panel::GitAct::Discard(vec![PathBuf::from("a.txt")]));
    frame(&mut view, &mut shell);
    // The question covers the list, so the other one is shown from here.
    let other = shell.git.repositories()[1].worktree_root.clone();
    shell.choose_repository(&other);
    frame(&mut view, &mut shell);
    assert_eq!(shell.git.message.text(), "for b");
    click(&mut shell, Hit::DialogButton(1));
    until(&mut shell, &mut view, "the discard", &|_| std::fs::read_to_string(&a).unwrap() == "one\n");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "two\n");
}

#[test]
fn a_conflict_is_marked_and_a_side_of_it_is_kept() {
    let folder = Folder::new("conflict");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().expect("git runs");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let notes = folder.0.join("notes.txt");
    let write = |middle: &str| std::fs::write(&notes, format!("one\n{middle}\nthree\n")).unwrap();
    write("two");
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["config", "core.autocrlf", "false"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    git(&["checkout", "-qb", "other"]);
    write("theirs");
    git(&["commit", "-qam", "theirs"]);
    git(&["checkout", "-q", "main"]);
    write("ours");
    git(&["commit", "-qam", "ours"]);
    git(&["merge", "other"]);

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    shell.open_path(notes.clone(), OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    let limit = Instant::now() + std::time::Duration::from_secs(20);
    while shell.code.conflicts.is_empty() {
        shell.event(Event::Woken);
        frame(&mut view, &mut shell);
        assert!(Instant::now() < limit, "no conflict: {:?}", shell.git.error);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    frame(&mut view, &mut shell);
    shot(&view, "conflict");
    click(&mut shell, Hit::Conflict(pane, 2, crate::features::git::conflict::Resolution::Incoming));
    let file = shell.workspace.pane_document(pane).unwrap();
    assert_eq!(&*shell.workspace.core.documents[&file].buffer.text_snapshot(), "one\ntheirs\nthree\n");
    frame(&mut view, &mut shell);
    assert!(shell.code.conflicts.is_empty());
}

#[test]
fn words_are_offered_without_a_server_and_a_bracket_brings_the_parameters() {
    let folder = Folder::new("words");
    let notes = folder.0.join("notes.txt");
    std::fs::write(&notes, "alphabet\n").unwrap();
    let mut shell = shell();
    shell.settings.language_features.completion.accept_on = "tab".into();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(notes, OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(9));
    frame(&mut view, &mut shell);
    for c in "alp".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    assert_eq!(shell.offered_completion().as_deref(), Some("alphabet"));
    chord(&mut shell, Key::Tab, false, false);
    assert_eq!(shell.workspace.editor(pane).unwrap().buffer().text(), "alphabet\nalphabet");

    // A row of the list is picked by pressing it, and nothing under it answers.
    for c in "\nalp".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    let row = shell.hits.rect_of(&Hit::PickRow(0)).expect("the list is shown");
    let (x, y) = row.center();
    assert!(!shell.controls.ui.covers(x, y), "what is under the list still takes the pointer");
    shell.event(Event::PointerDown { x, y, button: Button::Primary, mods: Modifiers::default(), clicks: 1 });
    shell.event(Event::PointerUp { x, y, button: Button::Primary });
    assert_eq!(shell.workspace.editor(pane).unwrap().buffer().text(), "alphabet\nalphabet\nalphabet");

    let main = folder.0.join("src/main.rs");
    let services = crate::ui::services::Services::offline();
    services.language().set_external(std::sync::Arc::new(Fake(main.clone())));
    shell.language.services = Some(services);
    shell.open_path(main, OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(0));
    frame(&mut view, &mut shell);
    shell.event(Event::Text('('));
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while !shell.signature_shown() {
        shell.serve();
        shell.event(Event::Tick);
        assert!(Instant::now() < limit, "no signature");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    shell.event(Event::Text(')'));
    assert!(!shell.signature_shown());
}

#[test]
fn saving_formats_first_when_the_language_asks() {
    let folder = Folder::new("on-save");
    let main = folder.0.join("src/main.rs");
    let mut shell = shell();
    let language = shell.settings.languages.entry("rust".into()).or_default();
    language.code_actions_on_save = vec!["source.organizeImports".into()];
    language.format_on_save = true;
    let services = crate::ui::services::Services::offline();
    services.language().set_external(std::sync::Arc::new(Fake(main.clone())));
    shell.language.services = Some(services);
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(main.clone(), OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(0));
    frame(&mut view, &mut shell);
    shell.event(Event::Text('x'));
    let file = shell.workspace.pane_document(pane).unwrap();
    chord(&mut shell, Key::Char('S'), true, false);
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while shell.workspace.core.documents[&file].is_dirty() || shell.save_steps_waiting() {
        shell.serve();
        shell.event(Event::Tick);
        assert!(Instant::now() < limit, "not saved");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let written = std::fs::read_to_string(&main).unwrap();
    assert_eq!(written, *shell.workspace.core.documents[&file].buffer.text_snapshot());
    assert!(written.contains("// formatted"), "{written}");
}

#[test]
fn the_output_is_filtered_and_what_is_dragged_over_is_copied() {
    use crate::features::output::{self, ChannelId, Group, Level};
    let channel = ChannelId::new("test.select");
    output::hub().declare(&channel, "Select test", Group::Application);
    for text in ["alpha one", "beta two", "alpha three"] {
        output::hub().append(&channel, Level::Info, text);
    }
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.show_dock(super::dock::Dock::Output);
    shell.dock.show_channel(channel);
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Dock(super::dock::DockHit::OutputFilter));
    for c in "alpha".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    let area = shell.hits.rect_of(&Hit::Dock(super::dock::DockHit::OutputArea)).unwrap();
    // From the start of the first message to past the end of the last.
    shell.event(Event::press(area.x + 160.0, area.y + 9.0));
    shell.event(Event::PointerMove { x: area.x + area.w - 20.0, y: area.y + 27.0 });
    frame(&mut view, &mut shell);
    shot(&view, "output");
    assert_eq!(shell.copy_output().as_deref(), Some("alpha one\nalpha three"));
}

#[test]
fn a_gif_plays_while_it_is_on_screen() {
    let folder = Folder::new("gif");
    let path = folder.0.join("blink.gif");
    {
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = image::codecs::gif::GifEncoder::new(file);
        encoder.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
        for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
            let pixels = image::RgbaImage::from_pixel(64, 64, image::Rgba(color));
            let delay = image::Delay::from_numer_denom_ms(30, 1);
            encoder.encode_frame(image::Frame::from_parts(pixels, 0, 0, delay)).unwrap();
        }
    }
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.open_path(path, OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let first = view.pixels().unwrap();
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(40));
        shell.event(Event::Tick);
        frame(&mut view, &mut shell);
        if view.pixels().unwrap() != first {
            break;
        }
        assert!(Instant::now() < limit, "the picture stands still");
    }
    assert!(shell.preview.animation_due().is_some());
    chord(&mut shell, Key::Char('W'), true, false);
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert!(shell.preview.animation_due().is_none(), "closed pictures stop");
}

#[test]
fn a_definition_outside_the_folders_is_read_without_being_asked_about() {
    let folder = Folder::new("inside");
    let library = Folder::new("library-with-a-rather-long-name-as-toolchain-sources-have");
    let target = library.0.join("src/main.rs");
    let services = crate::ui::services::Services::offline();
    services.language().set_external(std::sync::Arc::new(Fake(target.clone())));
    let mut shell = shell();
    shell.language.services = Some(services);
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    frame(&mut view, &mut shell);
    shell.add_folder(folder.0.clone());
    shell.jump(target.clone(), |_| 0..2);
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while shell.workspace.file_id_for_path(&target).is_none() {
        shell.serve();
        assert!(Instant::now() < limit, "not opened");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    shell.dialog = None;
    shell.asked.clear();
    shell.serve();
    frame(&mut view, &mut shell);
    assert!(shell.dialog.is_none(), "asked about a file only being read");
    let file = shell.workspace.file_id_for_path(&target).unwrap();
    assert!(shell.workspace.core.documents[&file].meta.read_only);
    let before = shell.workspace.core.documents[&file].buffer.text_snapshot();
    shell.event(Event::Text('x'));
    assert_eq!(*shell.workspace.core.documents[&file].buffer.text_snapshot(), *before);

    // The question for a deep folder keeps its words clear of the buttons.
    shell.ask_about(library.0.join("src/a/very/deep/folder/of/toolchain/library/sources/core/src/ops"));
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(16));
        frame(&mut view, &mut shell);
    }
    shot(&view, "trust");
}

#[test]
fn reveal_in_the_tree_opens_the_folders_of_a_path_written_either_way() {
    let first = Folder::new("reveal-first");
    let second = Folder::new("reveal-second");
    let folder = second.0.join("src").join("engine");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("mod.rs"), "text\n").unwrap();
    let mut shell = shell();
    shell.open_path(first.0.clone(), OpenMode::Permanent);
    shell.add_folder(second.0.clone());
    shell.open_path(folder.join("mod.rs"), OpenMode::Permanent);
    std::fs::write(first.0.join("other.txt"), "text\n").unwrap();
    shell.open_path(first.0.join("other.txt"), OpenMode::Permanent);
    // Git and the terminal name a file below a folder with `/`.
    shell.run(Command::RevealInTree(second.0.join("src/engine/mod.rs")));
    assert!(shell.explorer.rows.iter().any(|row| row.path == folder.join("mod.rs")), "the folders stayed shut");
    assert_eq!(shell.workspace.active_path(), Some(folder.join("mod.rs").as_path()), "its tab is shown");
}

#[test]
fn the_tree_follows_the_tab_in_front() {
    let folder = Folder::new("follow");
    let deep = folder.0.join("a").join("b");
    std::fs::create_dir_all(&deep).unwrap();
    let file = deep.join("file.rs");
    let last = folder.0.join("z79.txt");
    std::fs::write(&file, "text\n").unwrap();
    for at in 0..80 {
        std::fs::write(folder.0.join(format!("z{at:02}.txt")), "text\n").unwrap();
    }
    let mut shell = shell();
    shell.settings.explorer_auto_reveal = true;
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    let shown = |shell: &Shell, path: &Path| shell.explorer.rows.iter().any(|row| row.path == path);
    // Far down the list, the row is scrolled to.
    shell.open_path(last.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    assert!(shell.explorer.scroll > 0.0, "the row stayed out of sight");
    assert!(!shown(&shell, &file));
    // And the folders of another open.
    shell.open_path(file.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    assert!(shown(&shell, &file), "the folders stayed shut");
    assert!(shell.explorer.scroll <= ROW_H * 2.0, "{}", shell.explorer.scroll);
    // A folder shut by hand stays shut while the same tab is in front.
    shell.explorer.toggle(&folder.0.join("a"));
    for _ in 0..3 {
        frame(&mut view, &mut shell);
    }
    assert!(!shown(&shell, &file));
    // Turned off, nothing follows.
    shell.settings.explorer_auto_reveal = false;
    shell.open_path(last, OpenMode::Permanent);
    frame(&mut view, &mut shell);
    shell.open_path(file.clone(), OpenMode::Permanent);
    frame(&mut view, &mut shell);
    assert!(!shown(&shell, &file));
}

#[test]
fn the_branch_hub_lists_creates_and_deletes() {
    use super::branch_hub::HubHit;
    let folder = Folder::new("hub");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&folder.0)
            .args(args)
            .output()
            .expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    git(&["branch", "old-work"]);
    git(&["remote", "add", "origin", "https://example.invalid/x.git"]);

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    let wait = |shell: &mut Shell, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        while !done(shell) {
            shell.event(Event::Woken);
            assert!(Instant::now() < limit, "git did not answer: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut shell, &|s| s.git.repository().is_some());
    frame(&mut view, &mut shell);
    click(&mut shell, Hit::Branch);
    frame(&mut view, &mut shell);
    shot(&view, "hub");
    // The checked-out branch comes first, under its heading.
    assert!(shell.hits.rect_of(&Hit::Hub(HubHit::Row(1))).is_some());

    // A menu of the other branch offers to delete it, and asks first.
    let other = shell.hits.rect_of(&Hit::Hub(HubHit::More(2))).unwrap();
    click(&mut shell, Hit::Hub(HubHit::More(2)));
    frame(&mut view, &mut shell);
    shot(&view, "hub-menu");
    let menu = shell.popup.as_ref().unwrap_or_else(|| panic!("no menu at {other:?}")).area(shell.window);
    // Under its button, or over it with no room under; never on it.
    assert!(menu.y >= other.y + other.h || menu.y + menu.h <= other.y, "the menu {menu:?} covers {other:?}");
    chord(&mut shell, Key::Escape, false, false);

    // A name that is no branch is one to create.
    for c in "feature one".chars() {
        shell.event(Event::Text(c));
    }
    frame(&mut view, &mut shell);
    shot(&view, "hub-create");
    chord(&mut shell, Key::Enter, false, false);
    wait(&mut shell, &|s| !s.git.busy && s.branch().as_deref() == Some("feature-one"));
    assert!(shell.hub.is_none());
    assert_eq!(git(&["branch", "--show-current"]).trim(), "feature-one");
}

#[test]
fn a_merge_is_previewed_made_and_undone() {
    use super::git_ops::PreviewKind;
    use super::git_panel::GitAct;
    let folder = Folder::new("merge");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&folder.0)
            .args(args)
            .output()
            .expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    git(&["switch", "-qc", "feature"]);
    std::fs::write(folder.0.join("notes.txt"), "one\nfeature\n").unwrap();
    git(&["commit", "-qam", "Change the second note"]);
    git(&["switch", "-q", "main"]);
    // One file staged by hand, one not: only the first starts ticked.
    std::fs::write(folder.0.join("staged.txt"), "staged\n").unwrap();
    git(&["add", "staged.txt"]);
    std::fs::write(folder.0.join("src/main.rs"), "fn main() {}\n").unwrap();
    let before = git(&["rev-parse", "HEAD"]);

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    let wait = |shell: &mut Shell, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        while !done(shell) {
            shell.event(Event::Woken);
            assert!(Instant::now() < limit, "git did not answer: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut shell, &|s| s.git.entries.len() == 2);
    let ticked: Vec<(String, bool)> = shell
        .git
        .entries
        .iter()
        .map(|e| {
            let whole = shell.git.choice(e) == crate::features::git::commit_selection::CommitChoice::Included;
            (e.request.path.display().to_string().replace('\\', "/"), whole)
        })
        .collect();
    assert!(ticked.contains(&("staged.txt".into(), true)), "{ticked:?}");
    assert!(ticked.contains(&("src/main.rs".into(), false)), "{ticked:?}");
    chord(&mut shell, Key::Char('G'), true, true);
    frame(&mut view, &mut shell);
    shot(&view, "staged-note");
    // With the drawer shut again the history has room for its lists.
    chord(&mut shell, Key::Char('G'), true, true);

    shell.git_act(GitAct::Preview(PreviewKind::Merge, "feature".into()));
    frame(&mut view, &mut shell);
    shot(&view, "preview-merge");
    assert!(shell.dialog.is_some());
    click(&mut shell, Hit::DialogButton(1));
    wait(&mut shell, &|s| !s.git.busy && !s.git.operations.is_empty());
    assert_ne!(git(&["rev-parse", "HEAD"]), before);
    assert_eq!(std::fs::read_to_string(folder.0.join("notes.txt")).unwrap().replace('\r', ""), "one\nfeature\n");

    shell.show_history_of("main".into());
    shell.history.nav_view = super::history_nav::NavView::Operations;
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "operations");
    let id = shell.git.operations[0].id;
    click(&mut shell, Hit::History(super::history::HistoryHit::Undo(id)));
    wait(&mut shell, &|s| !s.git.busy && s.git.operations.is_empty());
    assert_eq!(git(&["rev-parse", "HEAD"]), before);
    // What was uncommitted before the merge is as it was.
    assert_eq!(git(&["status", "--porcelain"]).lines().count(), 2);
}

#[test]
fn the_history_widens_searches_changes_and_stashes_what_is_ticked() {
    use super::git_panel::GitAct;
    use super::history::{HistoryHit, Scope};
    let folder = Folder::new("history");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&folder.0)
            .args(args)
            .output()
            .expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    git(&["tag", "v1"]);
    git(&["switch", "-qc", "side"]);
    std::fs::write(folder.0.join("side.txt"), "needle\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "only on the side"]);
    git(&["switch", "-q", "main"]);
    std::fs::write(folder.0.join("notes.txt"), "changed\n").unwrap();
    std::fs::write(folder.0.join("new.txt"), "new\n").unwrap();

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    // The log reads on its own thread, which is looked at as frames are drawn.
    let mut until = |shell: &mut Shell, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        while !done(shell) {
            shell.event(Event::Woken);
            frame(&mut view, shell);
            assert!(Instant::now() < limit, "git did not answer: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        frame(&mut view, shell);
        view.pixels().unwrap();
    };
    until(&mut shell, &|s| s.git.entries.len() == 2);
    shell.show_dock(super::dock::Dock::Commits);
    let listed = |s: &Shell| s.history.oid_at(0).is_some() && s.history.oid_at(1).is_none();
    until(&mut shell, &listed);
    // Every branch's commits, then only the one that put a word in.
    click(&mut shell, Hit::History(HistoryHit::Scope(Scope::All)));
    until(&mut shell, &|s| s.history.oid_at(1).is_some());
    click(&mut shell, Hit::History(HistoryHit::ByContent));
    for c in "needle".chars() {
        shell.event(Event::Text(c));
    }
    chord(&mut shell, Key::Enter, false, false);
    until(&mut shell, &|s| listed(s) && s.history.subject_at(0) == Some("only on the side"));
    click(&mut shell, Hit::History(HistoryHit::Side(false)));
    until(&mut shell, &|s| s.hits.rect_of(&Hit::History(HistoryHit::NavArea)).is_none());
    click(&mut shell, Hit::History(HistoryHit::Side(false)));
    until(&mut shell, &|s| s.hits.rect_of(&Hit::History(HistoryHit::NavArea)).is_some());

    // A tag's menu shows it, compares it and deletes it.
    click(&mut shell, Hit::History(HistoryHit::View(super::history_nav::NavView::Tags)));
    until(&mut shell, &|s| s.hits.rect_of(&Hit::History(HistoryHit::NavArea)).is_some());
    let tag = (0..8).find(|&at| shell.history.ref_at(at).is_some_and(|r| r.1 == "v1")).unwrap();
    let spot = shell.hits.rect_of(&Hit::History(HistoryHit::Ref(tag))).unwrap();
    shell.ref_menu(spot.x + 20.0, spot.y, tag);
    let shots = |name: &str, shell: &mut Shell, view: &mut Offscreen| {
        frame(view, shell);
        shot(view, name);
    };
    let mut other = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shots("tag-menu", &mut shell, &mut other);
    chord(&mut shell, Key::Escape, false, false);

    // Only what is ticked goes into the stash.
    let at = shell.git.entries.iter().position(|e| e.request.path.ends_with("new.txt")).unwrap();
    let untracked = shell.git.entries[at].request.path.clone();
    assert!(shell.git.choices.choice(&untracked, true) == crate::features::git::commit_selection::CommitChoice::Excluded);
    shell.git_act(GitAct::StashTicked);
    let limit = Instant::now() + std::time::Duration::from_secs(20);
    while shell.git.busy {
        shell.event(Event::Woken);
        assert!(Instant::now() < limit);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(git(&["status", "--porcelain"]), "?? new.txt");
    assert_eq!(git(&["stash", "list"]).lines().count(), 1);

    // A file new to Git is listed with the rest of what a stash holds.
    git(&["stash", "push", "-q", "--include-untracked"]);
    let newest = git(&["rev-parse", "stash@{0}"]);
    shell.history.forget();
    let limit = Instant::now() + std::time::Duration::from_secs(20);
    let mut picked = false;
    while !shell.history.files_of(&newest).iter().any(|(_, path)| path.ends_with("new.txt")) {
        shell.event(Event::Woken);
        frame(&mut other, &mut shell);
        if !picked && let Some(at) = (0..12).find(|&at| shell.history.ref_at(at).is_some_and(|r| r.2 == newest)) {
            shell.history_click(HistoryHit::Ref(at), 1);
            picked = true;
        }
        assert!(Instant::now() < limit, "the stash was not read");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_commit_starts_from_an_earlier_message_or_the_template_and_may_skip_hooks() {
    use super::git_panel::GitAct;
    let folder = Folder::new("messages");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&folder.0)
            .args(args)
            .output()
            .expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "hooks"]);
    // A hook that refuses every commit.
    std::fs::create_dir_all(folder.0.join("hooks")).unwrap();
    std::fs::write(folder.0.join("hooks/pre-commit"), "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::write(folder.0.join("message.txt"), "# a comment\nscope: summary\n").unwrap();
    git(&["config", "commit.template", "message.txt"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "an earlier change", "--no-verify"]);
    std::fs::write(folder.0.join("notes.txt"), "changed\n").unwrap();

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Char('G'), true, true);
    let wait = |shell: &mut Shell, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        while !done(shell) {
            shell.event(Event::Woken);
            assert!(Instant::now() < limit, "git did not answer: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut shell, &|s| s.git.entries.len() == 1);
    // The box opens, and its button lists what to start from.
    let at = TIME.get() + 1.0;
    view.frame(&mut shell, at).unwrap();
    view.frame(&mut shell, at + 1.0).unwrap();
    TIME.set(at + 2.0);
    // Read ahead, so the press opens the list there and then.
    wait(&mut shell, &|s| s.git.starts().is_some());
    click(&mut shell, Hit::CommitHistory);
    assert!(shell.popup.is_some(), "the list waited for Git");
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "message-menu");
    chord(&mut shell, Key::Escape, false, false);
    frame(&mut view, &mut shell);
    // With nothing read yet, it opens once Git has answered.
    shell.git.starts = None;
    click(&mut shell, Hit::CommitHistory);
    assert!(shell.popup.is_none());
    wait(&mut shell, &|s| s.popup.is_some());
    chord(&mut shell, Key::Escape, false, false);
    shell.git_act(GitAct::UseMessage("scope: summary".into()));
    let backend = crate::infrastructure::git::service().unwrap().backend().clone();
    assert_eq!(backend.commit_template(&folder.0).unwrap().as_deref(), Some("scope: summary"));
    assert_eq!(backend.recent_messages(&folder.0, 6).unwrap(), ["an earlier change"]);

    // Skipping the hooks lets it through, for this commit alone.
    shell.git_act(GitAct::ToggleSkipHooks);
    shell.commit();
    wait(&mut shell, &|s| !s.git.busy && s.git.entries.is_empty());
    assert_eq!(git(&["log", "-1", "--format=%s"]), "scope: summary");
    assert!(!shell.git.skip_hooks);
}

#[test]
fn a_conflict_is_merged_with_both_sides_beside_the_file() {
    use crate::features::git::conflict::Resolution;
    let folder = Folder::new("merge-view");
    let notes = folder.0.join("notes.txt");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().expect("git runs");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let write = |word: &str| {
        let mut lines: Vec<String> = (1..=30).map(|n| format!("line {n}")).collect();
        lines[14] = word.to_owned();
        std::fs::write(&notes, lines.join("\n") + "\n").unwrap();
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["config", "core.autocrlf", "false"]);
    write("base");
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    git(&["switch", "-qc", "feature"]);
    write("from the feature");
    git(&["commit", "-qam", "theirs"]);
    git(&["switch", "-q", "main"]);
    write("from main");
    git(&["commit", "-qam", "ours"]);
    git(&["merge", "feature"]);

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    frame(&mut view, &mut shell);
    chord(&mut shell, Key::Char('G'), true, true);
    let mut until = |shell: &mut Shell, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        while !done(shell) {
            shell.event(Event::Woken);
            frame(&mut view, shell);
            assert!(Instant::now() < limit, "git did not answer: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        frame(&mut view, shell);
        frame(&mut view, shell);
    };
    until(&mut shell, &|s| s.git.entries.iter().any(|e| e.group == crate::features::git::ChangeGroup::Conflicts));
    // Let the panel finish sliding in before pressing in it.
    let at = TIME.get() + 1.0;
    TIME.set(at);
    until(&mut shell, &|_| true);
    click(&mut shell, Hit::Change(0));
    until(&mut shell, &|s| s.hits.rect_of(&Hit::MergeDone).is_some() && !s.code.conflicts.is_empty());
    let pane = shell.workspace.active_pane();
    let start = shell.code.conflicts[0].start;
    let mut other = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    assert!(shell.workspace.editor(pane).unwrap().cursor() > 0, "the caret went to the conflict");
    shell.event(Event::PointerMove { x: 100.0, y: 400.0 });
    frame(&mut other, &mut shell);
    frame(&mut other, &mut shell);
    shot(&other, "merge-view");
    // Markers left behind keep the file from being marked resolved.
    click(&mut shell, Hit::MergeDone);
    assert!(shell.hits.rect_of(&Hit::MergeDone).is_some());
    assert!(!git(&["ls-files", "-u"]).is_empty());
    click(&mut shell, Hit::Conflict(pane, start, Resolution::Incoming));
    until(&mut shell, &|s| s.code.conflicts.is_empty());
    frame(&mut other, &mut shell);
    shot(&other, "merge-resolved");
    // Starting over brings the conflict back, and closed to the text alone
    // it offers the three columns again.
    click(&mut shell, Hit::MergeAgain);
    until(&mut shell, &|s| !s.code.conflicts.is_empty());
    click(&mut shell, Hit::MergeClose);
    until(&mut shell, &|s| s.hits.rect_of(&Hit::OpenThreeWay(pane)).is_some());
    click(&mut shell, Hit::OpenThreeWay(pane));
    until(&mut shell, &|s| s.hits.rect_of(&Hit::MergeDone).is_some() && !s.code.conflicts.is_empty());
    let start = shell.code.conflicts[0].start;
    click(&mut shell, Hit::Conflict(pane, start, Resolution::Incoming));
    until(&mut shell, &|s| s.code.conflicts.is_empty());
    click(&mut shell, Hit::MergeDone);
    until(&mut shell, &|s| !s.git.busy && s.hits.rect_of(&Hit::MergeDone).is_none());
    assert!(git(&["ls-files", "-u"]).is_empty());
    assert!(std::fs::read_to_string(&notes).unwrap().contains("from the feature"));
}

#[test]
fn a_rebase_is_arranged_in_the_history_by_keys_and_dragging() {
    use super::git_panel::GitAct;
    use crate::features::git::types::RebaseAction;
    let folder = Folder::new("rebase");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    for name in ["second", "third", "fourth"] {
        std::fs::write(folder.0.join(format!("{name}.txt")), name).unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", name]);
    }

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    let wait = |shell: &mut Shell, view: &mut Offscreen, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        while !done(shell) {
            shell.event(Event::Woken);
            frame(view, shell);
            assert!(Instant::now() < limit, "git did not answer: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait(&mut shell, &mut view, &|s| s.git.repository().is_some());
    let second = git(&["rev-parse", "HEAD~2"]);
    shell.git_act(GitAct::OpenTodo(second));
    // Let the panel finish sliding in.
    let at = TIME.get() + 1.0;
    view.frame(&mut shell, at).unwrap();
    view.frame(&mut shell, at + 1.0).unwrap();
    TIME.set(at + 2.0);
    frame(&mut view, &mut shell);
    assert!(shell.hits.rect_of(&Hit::TodoRow(2)).is_some());

    // The focus starts at the oldest, which nothing can be folded into.
    shell.set_todo_action(0, RebaseAction::Fixup);
    shell.event(Event::Text('p'));
    // Up is towards the newer: the newest is dropped, then moved down one.
    chord(&mut shell, Key::Up, false, false);
    chord(&mut shell, Key::Up, false, false);
    shell.event(Event::Text('d'));
    shell.event(Event::Text('r'));
    for c in " again".chars() {
        shell.event(Event::Text(c));
    }
    chord(&mut shell, Key::Enter, false, false);
    frame(&mut view, &mut shell);
    // The newest, held and carried to the bottom, becomes the oldest.
    let from = shell.hits.rect_of(&Hit::TodoRow(2)).unwrap();
    let to = shell.hits.rect_of(&Hit::TodoRow(0)).unwrap();
    shell.event(Event::press(from.x + 12.0, from.y + from.h * 0.5));
    shell.event(Event::PointerMove { x: to.x + 12.0, y: to.y + to.h * 0.5 });
    shell.event(Event::release(to.x + 12.0, to.y + to.h * 0.5));
    // A drag ends with the subject shown, not typed over.
    chord(&mut shell, Key::Enter, false, false);
    frame(&mut view, &mut shell);
    shot(&view, "rebase-list");
    click(&mut shell, Hit::TodoStart);
    wait(&mut shell, &mut view, &|s| !s.git.busy && git(&["log", "-1", "--format=%s"]) == "third");
    assert_eq!(git(&["log", "--format=%s"]), "third\nsecond\nfourth again\nfirst");
}

#[test]
fn the_blame_column_names_each_run_and_shows_its_commit() {
    let folder = Folder::new("blame");
    let notes = folder.0.join("notes.txt");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "the first two lines"]);
    let first = git(&["rev-parse", "HEAD"]);
    std::fs::write(&notes, "one\ntwo\nthree\nfour\n").unwrap();
    git(&["commit", "-qam", "two more"]);

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    shell.open_path(notes, OpenMode::Permanent);
    let pane = shell.workspace.active_pane();
    // The column is a setting, turned on as the settings page does it.
    let column = |shell: &mut Shell, shown: bool| {
        let value = crate::features::settings::registry::Value::Bool(shown);
        shell.change_setting("git_blame_column", super::settings_page::Change::Set(value));
    };
    column(&mut shell, true);
    let limit = Instant::now() + std::time::Duration::from_secs(20);
    while shell.hits.rect_of(&Hit::BlameLine(pane, 2)).is_none() {
        shell.event(Event::Woken);
        frame(&mut view, &mut shell);
        assert!(Instant::now() < limit, "no blame: {:?}", shell.git.error);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    frame(&mut view, &mut shell);
    shot(&view, "blame-column");
    click(&mut shell, Hit::BlameLine(pane, 1));
    assert!(shell.terminals.open);
    assert_eq!(shell.history.picked(), Some(first.as_str()));
    for shown in [false, true] {
        column(&mut shell, shown);
        frame(&mut view, &mut shell);
        frame(&mut view, &mut shell);
        assert_eq!(shell.hits.rect_of(&Hit::BlameLine(pane, 1)).is_some(), shown);
    }
    // Unsaved edits are not what Git blames.
    shell.run(Command::Do(Action::ToggleOutput));
    shell.workspace.editor_mut(pane).unwrap().set_selection(Selection::caret(0));
    shell.focus = Focus::Text;
    shell.event(Event::Text('x'));
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    assert!(shell.hits.rect_of(&Hit::BlameLine(pane, 1)).is_none());
}

#[test]
fn a_folder_added_to_the_workspace_shows_its_repository_unprompted() {
    let folders = [Folder::new("woken-one"), Folder::new("woken-two")];
    for folder in &folders {
        let init = std::process::Command::new("git").arg("-C").arg(&folder.0).args(["init", "-q"]).status();
        assert!(init.expect("git runs").success());
    }
    let mut shell = shell();
    // As at start-up: a folder is open before there is a window to wake.
    shell.open_path(folders[0].0.clone(), OpenMode::Permanent);
    let woken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let told = woken.clone();
    shell.waker = Some(loog_render::Waker::new(move || told.store(true, std::sync::atomic::Ordering::SeqCst)));
    shell.watch_git();
    // Nothing is looked at unless the window is woken for it.
    let until = |shell: &mut Shell, count: usize| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        while shell.git.repositories().len() != count {
            if woken.swap(false, std::sync::atomic::Ordering::SeqCst) {
                shell.event(Event::Woken);
            }
            assert!(Instant::now() < limit, "never woken for {count}: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    until(&mut shell, 1);
    shell.add_folder(folders[1].0.clone());
    until(&mut shell, 2);
}

#[test]
fn the_project_menu_switches_between_repositories() {
    use super::git_panel::GitAct;
    let folders = [Folder::new("repo-one"), Folder::new("repo-two")];
    for folder in &folders {
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().expect("git runs");
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.invalid"]);
    }
    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folders[0].0.clone(), OpenMode::Permanent);
    shell.git.watch(folders.iter().map(|folder| folder.0.clone()).collect(), None);
    let limit = Instant::now() + std::time::Duration::from_secs(20);
    while shell.git.repositories().len() < 2 {
        shell.event(Event::Woken);
        frame(&mut view, &mut shell);
        assert!(Instant::now() < limit, "no repositories: {:?}", shell.git.error);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    shell.project_menu();
    frame(&mut view, &mut shell);
    frame(&mut view, &mut shell);
    shot(&view, "project-menu");
    chord(&mut shell, Key::Escape, false, false);
    let other = shell.git.repositories()[1].worktree_root.clone();
    shell.git_act(GitAct::ShowRepository(other.clone()));
    assert_eq!(shell.git.repository().map(|r| r.worktree_root.clone()), Some(other));
}

#[test]
fn what_the_remote_refuses_is_answered_and_the_rest_of_the_menus_work() {
    use super::git_ops::PreviewKind;
    use super::git_panel::GitAct;
    let (hub, folder, theirs) = (Folder::new("ways-hub"), Folder::new("ways"), Folder::new("ways-theirs"));
    let run = |at: &Path, args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(at).args(args).output().expect("git runs");
        assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let git = |args: &[&str]| run(&folder.0, args);
    let lines = |first: &str, last: &str| {
        let middle = (2..10).map(|n| format!("line {n}\n")).collect::<String>();
        format!("{first}\n{middle}{last}\n")
    };
    let bare = hub.0.join("bare.git");
    let address = bare.display().to_string().replace('\\', "/");
    let clone = theirs.0.join("clone");
    let identify = |at: &Path| {
        run(at, &["config", "user.name", "Test"]);
        run(at, &["config", "user.email", "test@example.invalid"]);
        run(at, &["config", "commit.gpgsign", "false"]);
        run(at, &["config", "core.hooksPath", "no-hooks"]);
        run(at, &["config", "core.autocrlf", "false"]);
    };
    run(&hub.0, &["init", "-q", "--bare", "-b", "main", &address]);
    git(&["init", "-q", "-b", "main"]);
    identify(&folder.0);
    // Divergence is refused, whatever the machine is set to do.
    git(&["config", "pull.ff", "only"]);
    git(&["config", "pull.rebase", "false"]);
    std::fs::write(folder.0.join("notes.txt"), lines("one", "ten")).unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    git(&["remote", "add", "origin", &address]);
    git(&["push", "-q", "-u", "origin", "main"]);
    run(&theirs.0, &["clone", "-q", "-c", "core.autocrlf=false", &address, "clone"]);
    identify(&clone);
    let push_from_there = |name: &str, text: &str| {
        run(&clone, &["pull", "-q", "--rebase"]);
        std::fs::write(clone.join(name), text).unwrap();
        run(&clone, &["add", "."]);
        run(&clone, &["commit", "-qm", "theirs"]);
        run(&clone, &["push", "-q"]);
    };
    push_from_there("theirs.txt", "theirs\n");
    std::fs::write(folder.0.join("ours.txt"), "ours\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "ours"]);

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    let mut wait = |shell: &mut Shell, what: &str, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(30);
        loop {
            shell.event(Event::Woken);
            frame(&mut view, shell);
            if !shell.git.busy && done(shell) {
                break;
            }
            assert!(Instant::now() < limit, "{what}: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        frame(&mut view, shell);
        frame(&mut view, shell);
    };
    // A refusal with a way round it says so on the notification line.
    let says = |shell: &Shell, title: &str| shell.notices.current().is_some_and(|n| n.title == title);
    let answer = |shell: &mut Shell, label: &str| {
        let told = shell.notices.current().expect("a notification");
        let at = told.actions.iter().position(|action| action.label == label).expect(label);
        let hit = Hit::Notice(super::notices::NoticeHit::Run(told.id, at));
        click(shell, hit);
    };
    wait(&mut shell, "status", &|s| s.git.repository().is_some_and(|r| r.upstream.is_some()));

    shell.git_sync(Sync::Push);
    wait(&mut shell, "rejected push", &|s| says(s, "The remote has commits you do not"));
    let told = shell.notices.current().unwrap().id;
    click(&mut shell, Hit::Notice(super::notices::NoticeHit::Dismiss(told)));
    shell.git_sync(Sync::Pull);
    wait(&mut shell, "diverged pull", &|s| says(s, "Both sides have new commits"));
    answer(&mut shell, "Rebase");
    wait(&mut shell, "rebasing pull", &|s| {
        !says(s, "Both sides have new commits") && folder.0.join("theirs.txt").exists()
    });
    git(&["push", "-q"]);

    // An edit in the way is stashed, and comes back after the pull.
    push_from_there("notes.txt", &lines("ONE", "ten"));
    std::fs::write(folder.0.join("notes.txt"), lines("one", "TEN")).unwrap();
    shell.git_sync(Sync::Pull);
    wait(&mut shell, "blocked pull", &|s| says(s, "Pull is blocked by your changes"));
    answer(&mut shell, "Stash, Pull and Restore");
    wait(&mut shell, "pull around the edit", &|_| {
        std::fs::read_to_string(folder.0.join("notes.txt")).is_ok_and(|text| text == lines("ONE", "TEN"))
    });
    assert_eq!(git(&["stash", "list"]), "");
    git(&["commit", "-qam", "both ends"]);

    // A remote is added, renamed, given another address and removed.
    let answer = |shell: &mut Shell, text: &str| {
        for c in text.chars() {
            shell.event(Event::Text(c));
        }
        chord(shell, Key::Enter, false, false);
    };
    shell.run(Command::Name(files::Naming::AddRemote));
    answer(&mut shell, "up");
    answer(&mut shell, &address);
    wait(&mut shell, "add remote", &|_| git(&["remote"]).contains("up"));
    shell.run(Command::Name(files::Naming::RemoteName("up".into())));
    answer(&mut shell, "mirror");
    wait(&mut shell, "rename remote", &|_| git(&["remote"]).contains("mirror"));
    shell.run(Command::Name(files::Naming::RemoteUrl("mirror".into())));
    answer(&mut shell, "x");
    wait(&mut shell, "address", &|_| git(&["remote", "get-url", "mirror"]).ends_with('x'));
    shell.git_act(GitAct::AskRemoveRemote("mirror".into()));
    wait(&mut shell, "remove question", &|s| s.dialog.is_some());
    click(&mut shell, Hit::DialogButton(1));
    wait(&mut shell, "remove remote", &|_| git(&["remote"]) == "origin");

    // A commit is checked out on its own, and the branch returned to.
    let earlier = git(&["rev-parse", "HEAD~1"]);
    shell.git_act(GitAct::Checkout(earlier.clone()));
    wait(&mut shell, "detach", &|_| git(&["branch", "--show-current"]).is_empty());
    shell.open_hub();
    wait(&mut shell, "hub", &|_| true);
    shell.hub = None;
    shell.git_act(GitAct::SwitchBack);
    wait(&mut shell, "back to the branch", &|_| git(&["branch", "--show-current"]) == "main");

    shell.log_commit_menu(300.0, 100.0, earlier.clone());
    wait(&mut shell, "commit menu", &|s| s.popup.is_some());
    chord(&mut shell, Key::Escape, false, false);

    // Two versions side by side.
    shell.git_act(GitAct::Compare(format!("{earlier}..main")));
    wait(&mut shell, "compare", &|s| read_diff(s).is_some_and(|d| d.sections.as_ref().is_some_and(|f| !f.is_empty())));

    // Looking at what a merge would bring leaves a way back to the question.
    git(&["switch", "-qc", "feature", "HEAD~1"]);
    std::fs::write(folder.0.join("feature.txt"), "feature\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "feature"]);
    git(&["switch", "-q", "main"]);
    shell.git_act(GitAct::Preview(PreviewKind::Merge, "feature".into()));
    wait(&mut shell, "preview", &|s| s.dialog.is_some());
    click(&mut shell, Hit::DialogLink);
    wait(&mut shell, "changes", &|s| {
        s.dialog.is_none() && read_diff(s).is_some_and(|d| d.revision.as_deref() == Some("HEAD...feature"))
    });
    let pane = shell.workspace.active_pane();
    click(&mut shell, Hit::DiffHead(pane, super::diff_head::HeadAct::Back));
    wait(&mut shell, "the preview again", &|s| s.dialog.is_some());
    click(&mut shell, Hit::DialogButton(0));

    // The other previewed operations, each made.
    let confirm = |shell: &mut Shell| {
        let last = shell.dialog.as_ref().expect("a question").buttons.len() - 1;
        click(shell, Hit::DialogButton(last));
    };
    let subject = || git(&["log", "-1", "--format=%s"]);
    let made = git(&["rev-parse", "HEAD"]);
    shell.git_act(GitAct::Preview(PreviewKind::CherryPick, "feature".into()));
    wait(&mut shell, "cherry-pick preview", &|s| s.dialog.is_some());
    confirm(&mut shell);
    wait(&mut shell, "cherry-pick", &|_| subject() == "feature");
    shell.git_act(GitAct::Preview(PreviewKind::Reset, made.clone()));
    wait(&mut shell, "reset preview", &|s| s.dialog.is_some());
    confirm(&mut shell);
    wait(&mut shell, "reset", &|_| git(&["rev-parse", "HEAD"]) == made);
    // The reset left the picked file behind, which would be in the way.
    std::fs::remove_file(folder.0.join("feature.txt")).unwrap();
    shell.git_act(GitAct::Preview(PreviewKind::Rebase, "feature".into()));
    wait(&mut shell, "rebase preview", &|s| s.dialog.is_some());
    confirm(&mut shell);
    wait(&mut shell, "rebase", &|_| git(&["merge-base", "HEAD", "feature"]) == git(&["rev-parse", "feature"]));
    // The rebased branch no longer follows on, and replaces the remote's.
    shell.git_act(GitAct::AskForcePush);
    wait(&mut shell, "force push question", &|s| s.dialog.is_some());
    confirm(&mut shell);
    wait(&mut shell, "force push", &|_| git(&["rev-parse", "origin/main"]) == git(&["rev-parse", "HEAD"]));
}

#[test]
fn two_versions_are_chosen_and_swapped_on_the_comparison_bar() {
    use super::git_panel::GitAct;
    let folder = Folder::new("compare");
    let notes = folder.0.join("notes.txt");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git").arg("-C").arg(&folder.0).args(args).output().expect("git runs");
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "core.hooksPath", "no-hooks"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "first"]);
    git(&["switch", "-qc", "feature"]);
    std::fs::write(&notes, "one\nfeature\n").unwrap();
    git(&["commit", "-qam", "Change the second note"]);
    git(&["switch", "-q", "main"]);

    let mut shell = shell();
    let mut view = Offscreen::new(WIDTH, HEIGHT, 1.0, GpuPreference::default()).unwrap();
    shell.open_path(folder.0.clone(), OpenMode::Permanent);
    shell.git.watch(vec![folder.0.clone()], None);
    let mut wait = |shell: &mut Shell, what: &str, done: &dyn Fn(&Shell) -> bool| {
        let limit = Instant::now() + std::time::Duration::from_secs(20);
        loop {
            shell.event(Event::Woken);
            frame(&mut view, shell);
            if done(shell) {
                break;
            }
            assert!(Instant::now() < limit, "{what}: {:?}", shell.git.error);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        frame(&mut view, shell);
        frame(&mut view, shell);
        shot(&view, what);
    };
    // The number of lines added and removed by what is shown.
    let shows = |s: &Shell, range: &str| {
        read_diff(s).is_some_and(|d| d.revision.as_deref() == Some(range) && d.additions() + d.deletions() > 0)
    };
    wait(&mut shell, "status", &|s| s.git.repository().is_some());
    shell.git_act(GitAct::Compare("main..feature".into()));
    wait(&mut shell, "compare-bar", &|s| shows(s, "main..feature"));
    let pane = shell.workspace.active_pane();

    click(&mut shell, Hit::CompareSwap(pane));
    wait(&mut shell, "compare-swapped", &|s| shows(s, "feature..main"));
    // The commits only one side has stand above the files.
    click(&mut shell, Hit::DiffHead(pane, super::diff_head::HeadAct::Show(0)));
    wait(&mut shell, "compare-commit-shown", &|s| s.history.selected.is_some());
    click(&mut shell, Hit::CompareSide(pane, true));
    wait(&mut shell, "compare-sides", &|s| s.popup.is_some());
    chord(&mut shell, Key::Escape, false, false);

    // The working tree changes places too, read the other way round.
    std::fs::write(&notes, "one\ntwo\nthree\n").unwrap();
    shell.git_act(GitAct::Compare("main..".into()));
    wait(&mut shell, "compare-worktree", &|s| shows(s, "main.."));
    let forth = read_diff(&shell).map(|d| (d.additions(), d.deletions())).unwrap();
    click(&mut shell, Hit::CompareSwap(pane));
    wait(&mut shell, "compare-worktree-swapped", &|s| shows(s, "..main"));
    let back = read_diff(&shell).map(|d| (d.additions(), d.deletions())).unwrap();
    assert_eq!(back, (forth.1, forth.0));

    shell.git_act(GitAct::Compare("main...feature".into()));
    wait(&mut shell, "compare-only", &|s| shows(s, "main...feature"));
    click(&mut shell, Hit::CompareBoth(pane));
    wait(&mut shell, "compare-both", &|s| shows(s, "main..feature"));
}
