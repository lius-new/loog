//! What to start from: the welcome page, the side bar with no folder open, the
//! recent list and cloning a repository.

use super::*;
use super::super::icons;
use super::super::kit::text_top;
use crate::features::localization::{tr, tr_with};
use crate::ui::cloning::Cloning;
use crate::ui::recents;
use crate::domain::recent::{Owner, RecentId};
use loog_render::{Color, Font};

/// The rows the welcome page offers: an icon, a label and what it does.
pub(super) fn welcome() -> [(icondata::Icon, &'static str, Command); 6] {
    [
        (icondata::VsFolderOpened, tr("Open Folder…"), Command::OpenFolder),
        (icondata::VsFile, tr("Open File…"), Command::OpenFiles),
        (icondata::VsCloudDownload, tr("Clone Repository..."), Command::Do(Action::CloneRepository)),
        (icondata::VsNewFile, tr("New File"), Command::NewFile),
        (icondata::VsTerminalCmd, tr("Open Command Palette"), Command::Do(Action::OpenCommandPalette)),
        (icondata::VsSettingsGear, tr("Open Settings"), Command::Do(Action::OpenSettings)),
    ]
}

const ROW: f32 = 32.0;
const RECENT_ROW: f32 = 46.0;
const GAP: f32 = 2.0;
const TITLE: f32 = 22.0;
const GROUP: f32 = 30.0;
/// The most recent entries the page lists.
pub(super) const RECENT_SHOWN: usize = 5;

/// A section's title, in small spaced letters.
fn section(canvas: &mut Canvas<'_>, x: f32, y: f32, title: &str) {
    let mut x = x;
    for letter in title.chars() {
        let letter = letter.to_string();
        canvas.text(x, y, 10.0, c().text_dim, &letter);
        x += canvas.text_width(10.0, &letter) + 0.8;
    }
}

/// `path` cut to `room` from its front, which keeps the folder's own name.
fn from_the_end(canvas: &mut Canvas<'_>, size: f32, room: f32, path: &str) -> String {
    if canvas.text_width(size, path) <= room {
        return path.to_owned();
    }
    let mut rest = path;
    while !rest.is_empty() {
        let mut chars = rest.chars();
        chars.next();
        rest = chars.as_str();
        let cut = format!("…{rest}");
        if canvas.text_width(size, &cut) <= room {
            return cut;
        }
    }
    String::new()
}

/// The colour of an entry's tile: the same every time for the same name.
fn tile_color(name: &str) -> Color {
    let colors = [c().accent, Color::rgb(0x4ade80), c().warning, c().error, Color::rgb(0x22d3ee)];
    colors[name.bytes().map(usize::from).sum::<usize>() % colors.len()]
}

impl Shell {
    /// Why the recent entry cannot be opened now, if it cannot.
    pub(super) fn unavailable(&self, id: &RecentId) -> Option<String> {
        let Owner::Extension(owner) = &id.owner else { return None };
        let entry = self.recents.list.get(id)?;
        match &self.language.services {
            Some(services) => services.recent_status(owner, entry.version.as_deref())?.availability.err(),
            None => Some(tr("Extensions are not available").to_owned()),
        }
    }

    /// Whether the entry is the folder that is open, which stays in the list.
    pub(super) fn is_open(&self, id: &RecentId) -> bool {
        id.owner == Owner::Application
            && self.explorer.root().is_some_and(|root| {
                recents::plain(PathBuf::from(&id.key)) == recents::plain(root.to_path_buf())
            })
    }

    pub(super) fn open_recent(&mut self, id: &RecentId) {
        if let Some(reason) = self.unavailable(id) {
            self.message = Some(reason);
            return;
        }
        match &id.owner {
            Owner::Application => {
                let path = recents::plain(PathBuf::from(&id.key));
                if path.is_dir() {
                    self.open_path(path, OpenMode::Permanent);
                } else {
                    self.message = Some(tr("This folder cannot be opened").to_owned());
                }
            }
            Owner::Extension(owner) => {
                if let Some(services) = &self.language.services {
                    services.activate_recent(owner, &id.key);
                    self.serve();
                }
            }
        }
    }

    pub(super) fn forget_recent(&mut self, id: &RecentId) {
        if self.is_open(id) {
            return;
        }
        let Some(entry) = self.recents.forget(id) else { return };
        if let (Owner::Extension(owner), Some(services)) = (&entry.owner, &self.language.services) {
            services.recent_removed(owner, &entry.key);
            self.serve();
        }
    }

    pub(super) fn draw_welcome(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        // One centred column: the mark and the name, what to start with, then
        // what was opened before. A short window gets the smaller mark.
        let rows = welcome();
        let start = TITLE + rows.len() as f32 * (ROW + GAP) - GAP;
        let wanted = self.recents.list.len().min(RECENT_SHOWN);
        let recent = match wanted {
            0 => 0.0,
            n => GROUP + TITLE + n as f32 * (RECENT_ROW + GAP) - GAP,
        };
        let full = area.h >= 104.0 + 26.0 + 16.0 + 38.0 + start + recent + 48.0;
        let (mark_w, mark_h, name_gap, after) =
            if full { (148.0, 104.0, 26.0, 38.0) } else { (104.0, 73.0, 20.0, 28.0) };
        let tall = mark_h + name_gap + 16.0 + after + start + recent;
        let mut y = area.y + ((area.h - tall) * 0.5).max(24.0);
        let center = area.x + area.w * 0.5;
        let wide = (area.w - 64.0).clamp(0.0, 440.0);
        let left = center - wide * 0.5;
        let bottom = area.y + area.h;
        canvas.clip(area, |canvas| {
            // A soft glow behind the mark, in its two colours.
            let halo = Rect::new(center - 260.0, y + mark_h * 0.5 + 24.0 - 160.0, 520.0, 320.0);
            for (color, alpha, reach) in [(Color::rgb(0x6366f1), 41, 1.0), (Color::rgb(0xfb7185), 13, 0.7)] {
                let stops = [(0.0, color.with_alpha(alpha)), (reach, color.with_alpha(0))];
                canvas.paint(halo, 0.0, &loog_render::Paint::Radial { stops: &stops, shift: 0.0 });
            }
            icons::mark(canvas, Rect::new(center - mark_w * 0.5, y, mark_w, mark_h));
            y += mark_h + name_gap;
            let spaced = 4.0 * canvas.text_width(13.0, "L") + 3.0 * 5.5;
            for (index, letter) in ["L", "O", "O", "G"].into_iter().enumerate() {
                let x = center - spaced * 0.5 + index as f32 * (canvas.text_width(13.0, "L") + 5.5);
                canvas.text(x, y, 13.0, c().text_muted, letter);
            }
            y += 16.0 + after;
            section(canvas, left + 10.0, y, tr("START"));
            y += TITLE;
        });
        for (index, (icon, label, command)) in rows.into_iter().enumerate() {
            let r = Rect::new(left, y + index as f32 * (ROW + GAP), wide, ROW);
            // Only whole rows are offered.
            if r.y + r.h > bottom {
                return;
            }
            let keys = match command {
                Command::Do(action) => self.shortcut_of(action),
                _ => String::new(),
            };
            let ui = &mut self.controls.ui;
            let look = loog_ui::kit::hot(ui, loog_ui::kit::place_id(r, 34), label, r);
            loog_ui::kit::row_fill(canvas, ui, r, 8.0, look, None);
            icons::draw(canvas, icon, r.x + 18.0, r.y + r.h * 0.5, 16.0, c().text_dim);
            let color = c().text_muted.mix(c().text_bright, look.glow);
            canvas.text(r.x + 37.0, text_top(r, 13.0), 13.0, color, label);
            let taken = canvas.text_width(10.0, &keys);
            canvas.text(r.x + r.w - 10.0 - taken, text_top(r, 10.0), 10.0, c().text_faint, &keys);
            self.hits.push(r, Hit::Welcome(index));
        }
        y += start - TITLE + GROUP;
        if wanted == 0 || y + TITLE + RECENT_ROW > bottom {
            return;
        }
        section(canvas, left + 10.0, y, tr("RECENT"));
        y += TITLE;
        for index in 0..wanted {
            let r = Rect::new(left, y + index as f32 * (RECENT_ROW + GAP), wide, RECENT_ROW);
            if r.y + r.h > bottom {
                return;
            }
            self.draw_recent(canvas, r, index);
        }
    }

    fn draw_recent(&mut self, canvas: &mut Canvas<'_>, r: Rect, index: usize) {
        let entry = &self.recents.list.entries()[index];
        let (id, name) = (entry.id(), entry.label.clone());
        let detail = match crate::features::explorer::roots::entry_path(entry) {
            Some(path) => recents::plain(path).display().to_string(),
            None => entry.detail.clone().unwrap_or_default(),
        };
        let unavailable = self.unavailable(&id);
        let removable = !self.is_open(&id);
        let ui = &mut self.controls.ui;
        let look = loog_ui::kit::hot(ui, loog_ui::kit::place_id(r, 35), &name, r);
        if unavailable.is_none() {
            loog_ui::kit::row_fill(canvas, ui, r, 8.0, look, None);
        }
        let tint = tile_color(&name);
        let tile = Rect::new(r.x + 10.0, r.y + 8.0, 30.0, 30.0);
        canvas.round(tile, 8.0, c().bg.mix(tint, 0.18));
        let initial: String = name.chars().next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
        canvas.font(Font::BOLD, |canvas| {
            let x = tile.x + (tile.w - canvas.text_width(13.0, &initial)) * 0.5;
            canvas.text(x, text_top(tile, 13.0), 13.0, tint, &initial);
        });
        let forget = Rect::new(r.x + r.w - 30.0, r.y + 13.0, 20.0, 20.0);
        let from = tile.x + tile.w + 12.0;
        let room = forget.x - 6.0 - from;
        let color = match unavailable {
            Some(_) => c().text_dim,
            None => c().text_soft.mix(c().text_bright, look.glow),
        };
        canvas.text_fit(from, r.y + 6.0, room, 13.0, color, &name);
        let line = unavailable.clone().unwrap_or_else(|| from_the_end(canvas, 10.0, room, &detail));
        canvas.text_fit(from, r.y + 26.0, room, 10.0, c().text_dim, &line);
        if unavailable.is_none() {
            self.hits.push(r, Hit::Recent(index));
        }
        // It shows while the pointer is on the row; on a row that cannot be
        // opened, which takes no pointer, always.
        let shown = if unavailable.is_some() { 1.0 } else { look.glow };
        if removable && shown > 0.0 {
            let ui = &mut self.controls.ui;
            let over = loog_ui::kit::hot(ui, loog_ui::kit::place_id(forget, 36), "", forget);
            loog_ui::kit::row_fill(canvas, ui, forget, 4.0, over, None);
            icons::draw(canvas, icondata::VsClose, forget.x + 10.0, forget.y + 10.0, 12.0, c().text_muted.fade(shown));
            self.hits.push(forget, Hit::RecentForget(index));
        }
    }

    /// The side bar with no folder open: what it is for, and how to open one.
    pub(super) fn draw_no_folder(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        let center = area.x + area.w * 0.5;
        canvas.clip(area, |canvas| {
            let tile = Rect::new(center - 24.0, area.y + 28.0, 48.0, 48.0);
            canvas.outline(tile, 10.0, 1.0, c().surface, c().border);
            icons::draw(canvas, icondata::VsFolder, center, tile.y + 24.0, 24.0, c().text_dim);
            let centred = |canvas: &mut Canvas<'_>, top: f32, size: f32, color: Color, words: &str| {
                let x = center - canvas.text_width(size, words) * 0.5;
                canvas.text(x.max(area.x + 14.0), top, size, color, words);
            };
            canvas.font(Font::BOLD, |canvas| {
                let line = Rect::new(area.x, area.y + 88.0, area.w, 20.0);
                centred(canvas, text_top(line, UI_SIZE), UI_SIZE, c().text, tr("No Folder Opened"));
            });
            for (top, words) in [
                (111.0, tr("Open a directory to explore files,")),
                (127.0, tr("track changes, and start editing.")),
            ] {
                let line = Rect::new(area.x, area.y + top, area.w, 17.0);
                centred(canvas, text_top(line, 10.0), 10.0, c().text_dim, words);
            }
        });
        let button = Rect::new(area.x + 14.0, area.y + 164.0, area.w - 28.0, 34.0);
        if button.y + button.h > area.y + area.h {
            return;
        }
        let name = self.controls.name(Hit::OpenFolder);
        let label = tr("Open Folder");
        let node = loog_ui::core::Node::new(name, loog_render::Role::Button, label, button, loog_ui::core::Behaviour::Press);
        let look = self.controls.ui.add(node);
        let style = loog_ui::forms::ButtonStyle {
            variant: loog_ui::forms::Variant::Outline,
            icon: Some(loog_ui::icons::Icon::Folder),
            leading: true,
            icon_ink: Some(c().accent),
            fill: Some(c().surface),
            ..Default::default()
        };
        canvas.font(Font::BOLD, |canvas| {
            loog_ui::forms::face(canvas, &mut self.controls.ui, button, label, style, look);
        });
        self.hits.push(button, Hit::OpenFolder);

        let row = Rect::new(area.x + 14.0, area.y + 202.0, area.w - 28.0, 30.0);
        if row.y + row.h > area.y + area.h {
            return;
        }
        let keys = self.shortcut_of(Action::CloneRepository);
        let ui = &mut self.controls.ui;
        let look = loog_ui::kit::hot(ui, loog_ui::kit::place_id(row, 37), tr("Clone Repository..."), row);
        loog_ui::kit::row_fill(canvas, ui, row, 4.0, look, None);
        icons::draw(canvas, icondata::VsSourceControl, row.x + 19.0, row.y + 15.0, 14.0, c().text_faint);
        let taken = canvas.text_width(9.0, &keys);
        let room = row.w - 46.0 - taken;
        canvas.text_fit(row.x + 34.0, text_top(row, UI_SIZE), room, UI_SIZE, c().text_muted, tr("Clone Repository..."));
        canvas.text(row.x + row.w - 12.0 - taken, text_top(row, 9.0), 9.0, c().text_faint, &keys);
        self.hits.push(row, Hit::CloneRow);
    }

    // ---- cloning ------------------------------------------------------------

    /// Takes the address typed for a clone and asks where to put it; what is
    /// wrong with it is said beside it.
    pub(super) fn accept_clone_url(&mut self, url: &str) {
        let problem = if url.is_empty() {
            Some("Enter a repository URL.")
        } else if crate::features::git::clone_url::repository_directory_name(url).is_none() {
            Some("The repository URL has no project name.")
        } else {
            None
        };
        if let Some(prompt) = &mut self.prompt {
            prompt.error = problem.map(|text| tr(text).to_owned());
        }
        if problem.is_none() {
            self.requests.push(Request::PickPaths {
                tag: CLONE_INTO,
                folder: true,
                multiple: false,
                filters: Vec::new(),
            });
        }
    }

    /// The folder to clone into was chosen.
    pub(super) fn clone_into(&mut self, parent: PathBuf) {
        let Some(prompt) = &self.prompt else { return };
        let url = prompt.field.text().trim().to_owned();
        let Some(name) = crate::features::git::clone_url::repository_directory_name(&url) else { return };
        let target = parent.join(&name);
        match self.start_clone(url, target, name) {
            Ok(()) => self.prompt = None,
            Err(message) => {
                if let Some(prompt) = &mut self.prompt {
                    prompt.error = Some(message);
                }
            }
        }
    }

    pub(super) fn start_clone(&mut self, url: String, target: PathBuf, name: String) -> Result<(), String> {
        if self.cloning.is_some() {
            return Err(tr("A clone is already running.").to_owned());
        }
        self.cloning = Some(Cloning::start(url, target, name, self.waker.clone())?);
        Ok(())
    }

    /// Opens what was cloned, or says why there is nothing to open.
    pub(super) fn poll_clone(&mut self) {
        let Some(result) = self.cloning.as_ref().and_then(Cloning::finished) else { return };
        let Some(clone) = self.cloning.take() else { return };
        match result {
            Ok(()) => {
                self.message = Some(tr_with("Cloned {name}", &[("name", &clone.name)]));
                self.open_path(clone.target, OpenMode::Permanent);
            }
            Err(error) if error.kind == crate::features::git::error::GitErrorKind::Cancelled => {
                self.message = Some(tr("Clone cancelled").to_owned());
            }
            Err(error) => {
                self.dialog = Some(Dialog {
                    title: tr_with("Could not clone {name}", &[("name", &clone.name)]),
                    message: error.user_message().to_string(),
                    buttons: vec![
                        (tr("Close"), Command::Dismiss),
                        (tr("Retry"), Command::Clone(clone.url, clone.target, clone.name)),
                    ],
                    selected: 1,
                });
            }
        }
    }

    /// The running clone in the status bar, with a way to stop it. Returns the
    /// width it takes.
    pub(super) fn draw_clone_status(&mut self, canvas: &mut Canvas<'_>, bar: Rect, x: f32) -> f32 {
        let Some(clone) = &self.cloning else { return 0.0 };
        let mut text = tr_with("Cloning {name}", &[("name", &clone.name)]);
        if let Some(percent) = clone.percent() {
            text = format!("{text} {percent}%");
        }
        let y = text_top(bar, 12.0);
        canvas.text(x, y, 12.0, c().text_muted, &text);
        let after = x + canvas.text_width(12.0, &text) + 10.0;
        let label = tr("Cancel");
        let wide = canvas.text_width(12.0, label);
        let button = Rect::new(after - 4.0, bar.y, wide + 8.0, bar.h);
        let ui = &mut self.controls.ui;
        let look = loog_ui::kit::hot(ui, loog_ui::core::id("cancel-clone"), label, button);
        loog_ui::kit::row_fill(canvas, ui, button, 4.0, look, None);
        canvas.text(after, y, 12.0, c().accent, label);
        self.hits.push(button, Hit::CancelClone);
        after + wide + 16.0 - x
    }
}
