//! Checking for a newer release on a worker thread, and the title bar button
//! and Settings row that check, download, install or open it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use loog_render::Rect;

use super::*;
use super::super::icons;
use super::super::kit::text_top;
use crate::features::localization::{tr, tr_with};
use crate::features::update::{Intent, Model, Release, Stage, Version};
use crate::infrastructure::update;

/// Let startup settle before the first request.
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const BADGE_H: f32 = 20.0;

pub(crate) enum News {
    /// The daily check is due.
    Due,
    Checked(Result<Release, String>),
    Received(u64),
    Downloaded(Result<PathBuf, String>),
}

#[derive(Default)]
pub(crate) struct Updates {
    pub(crate) model: Model,
    inbox: Arc<Mutex<Vec<News>>>,
}

fn post(inbox: &Mutex<Vec<News>>, waker: &Option<Waker>, news: News) {
    inbox.lock().unwrap().push(news);
    if let Some(waker) = waker {
        waker.wake();
    }
}

impl Shell {
    /// Builds without an update feed never check.
    pub(super) fn start_updates(&mut self) {
        let install = update::install_kind();
        self.updates.model.set_install_kind(install);
        if install.is_none() || update::platform().is_none() {
            return;
        }
        let (inbox, waker) = (self.updates.inbox.clone(), self.waker.clone());
        // Ends with the process.
        let _ = std::thread::Builder::new().name("loog-update-timer".to_owned()).spawn(move || {
            let mut wait = FIRST_CHECK;
            loop {
                std::thread::sleep(wait);
                wait = CHECK_INTERVAL;
                post(&inbox, &waker, News::Due);
            }
        });
    }

    fn check_for_update(&mut self) {
        let (inbox, waker) = (self.updates.inbox.clone(), self.waker.clone());
        let spawned = update::platform().and_then(|platform| {
            std::thread::Builder::new()
                .name("loog-update-check".to_owned())
                .spawn(move || post(&inbox, &waker, News::Checked(update::check(platform))))
                .ok()
        });
        if spawned.is_none() {
            self.updates.model.finish_check(Err("could not start the check".to_owned()), &Version::current());
        }
    }

    pub(super) fn take_updates(&mut self) {
        let news = std::mem::take(&mut *self.updates.inbox.lock().unwrap());
        for news in news {
            match news {
                News::Due => {
                    if self.settings.check_for_updates && self.updates.model.begin_check() {
                        self.check_for_update();
                    }
                }
                News::Checked(result) => self.updates.model.finish_check(result, &Version::current()),
                News::Received(bytes) => {
                    self.updates.model.download_progress(bytes);
                }
                News::Downloaded(result) => {
                    if let Err(error) = self.updates.model.finish_download(result) {
                        self.fail_update(tr_with("Could not download the update: {error}", &[("error", &error)]));
                    }
                }
            }
        }
    }

    fn fail_update(&mut self, text: String) {
        let title = tr("Update").to_owned();
        self.report_failure("app", "Loog", &title, text, None);
    }

    /// The press of the title bar button or of the Settings action.
    pub(super) fn activate_update(&mut self) {
        match self.updates.model.click() {
            Some(Intent::Check) => self.check_for_update(),
            Some(Intent::Download(asset)) => {
                let (inbox, waker) = (self.updates.inbox.clone(), self.waker.clone());
                let spawned = std::thread::Builder::new().name("loog-update-download".to_owned()).spawn(move || {
                    let mut told = std::time::Instant::now();
                    let result = update::download(&asset, |received| {
                        // Each piece would be a frame of its own.
                        if told.elapsed() >= Duration::from_millis(100) {
                            told = std::time::Instant::now();
                            post(&inbox, &waker, News::Received(received));
                        }
                    });
                    post(&inbox, &waker, News::Downloaded(result));
                });
                if let Err(error) = spawned {
                    let error = error.to_string();
                    let _ = self.updates.model.finish_download(Err(error.clone()));
                    self.fail_update(tr_with("Could not download the update: {error}", &[("error", &error)]));
                }
            }
            Some(Intent::OpenPage(url)) => {
                if let Err(error) = update::open_page(&url) {
                    let text = tr_with("Could not open {url}: {error}", &[("url", &url), ("error", &error.to_string())]);
                    self.fail_update(text);
                }
            }
            Some(Intent::Install(installer)) => {
                update::install_on_exit(installer);
                self.requests.push(Request::Close);
            }
            None => {}
        }
    }

    /// The button left of the window's own, while there is a release to speak
    /// of. Returns the width it takes.
    pub(super) fn draw_update_button(&mut self, canvas: &mut Canvas<'_>, right: f32) -> f32 {
        let Some(indicator) = self.updates.model.indicator() else { return 0.0 };
        let wide = canvas.text_width(12.0, &indicator.text) + 32.0;
        let area = Rect::new(right - wide - 6.0, (TITLE_H - BADGE_H) * 0.5, wide, BADGE_H);
        let actionable = !matches!(indicator.stage, Stage::Downloading(_));
        if actionable {
            super::controls::plate(canvas, &mut self.controls.ui, area);
            self.hits.push(area, Hit::Update);
        }
        let (icon, color) = match indicator.stage {
            Stage::Available => (icondata::VsCloudDownload, c().accent),
            Stage::Downloading(_) => (icondata::VsCloudDownload, c().text_dim),
            Stage::Ready => (icondata::VsRefresh, c().accent),
        };
        icons::draw(canvas, icon, area.x + 14.0, area.y + area.h * 0.5, 14.0, color);
        canvas.text(area.x + 25.0, text_top(area, 12.0), 12.0, color, &indicator.text);
        if let Stage::Downloading(percent) = indicator.stage {
            let track = Rect::new(area.x + 6.0, area.y + area.h - 3.0, area.w - 12.0, 2.0);
            let id = loog_ui::core::id("update progress");
            let done = f32::from(percent) / 100.0;
            loog_ui::display::progress_bar(canvas, &mut self.controls.ui, id, track, done, 1.0, c().border);
        }
        wide + 12.0
    }
}
