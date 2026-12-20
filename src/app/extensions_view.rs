//! Extensions page composition.
//!
//! Installed entries come from the extension host; imports use the same package
//! installer as the command palette.
use crate::app::context::AppContext;
use crate::ui::components::state_access::StateAccess;
use crate::ui::extensions_binding::{Action, Binding, Command, DetailTab, IconImage};
use lgui::core::{UiFocusHandle, UiId};
use lgui::prelude::{Element, UiRect};

mod installed;
#[cfg(test)]
mod markdown_tests;
#[cfg(test)]
mod sample;

pub(crate) use installed::frame as installed_frame;

#[cfg(test)]
static FRAME: std::sync::LazyLock<crate::ui::extensions_binding::Frame> =
    std::sync::LazyLock::new(sample::frame);

/// Whether an enabled extension failed to start, which the title bar flags.
pub fn needs_attention(state: &AppContext) -> bool {
    state
        .services()
        .and_then(|runtime| runtime.extensions())
        .is_some_and(|host| host.needs_attention())
}

pub fn binding(state: &AppContext) -> Binding {
    binding_in(state, None)
}

fn icon_thumbnail(image: &IconImage, edge: u32) -> Option<crate::domain::media::Thumbnail> {
    crate::infrastructure::image_filesystem::thumbnail(image.identity, &image.bytes, edge)
}

fn binding_in(state: &AppContext, pane: Option<crate::domain::identity::PaneId>) -> Binding {
    let writer = state.clone();
    let reader = state.clone();
    let documents = state.clone();
    Binding::new(
        StateAccess::project(
            state.model(),
            |app| &app.extensions_ui,
            |app| &mut app.extensions_ui,
        ),
        move || {
            let Some(host) = reader.services().and_then(|runtime| runtime.extensions()) else {
                return crate::ui::extensions_binding::Frame::default();
            };
            let frame = host.frame();
            // The page shows the first result of a search without it being clicked;
            // a registry extension's README comes from its details file, so ask for
            // the details of whatever is shown. It does nothing once they are at hand.
            let ui = reader.get().extensions_ui.clone();
            if let Some(id) = crate::ui::extensions_page::shown(&frame, &ui)
                && frame
                    .available
                    .iter()
                    .any(|entry| entry.id == id)
            {
                host.load_details(&reader, &id);
            }
            frame
        },
        move |command| run(&writer, command),
    )
    .with_icon_thumbnail(icon_thumbnail)
    .with_documentation(move |entry, tab| {
        let document = entry.documentation(tab)?;
        let app = documents.get();
        let view = pane
            .and_then(|pane| app.workspace.pane(pane).and_then(|pane| pane.active()))
            .or_else(|| app.workspace.active())
            .and_then(|id| app.workspace.view(id));
        Some(
            match (
                documents.services().and_then(|runtime| runtime.markdown()),
                view,
            ) {
                (Some(service), Some(view)) => service.bind_extension_card(
                    view.id,
                    view.input_generation,
                    &entry.id,
                    tab,
                    document,
                ),
                _ => document.content.clone().into(),
            },
        )
    })
}

pub fn run(state: &AppContext, command: Command) {
    if command == Command::Import {
        import_package(state);
        return;
    }
    if let Command::Act(action @ (Action::Enable | Action::Disable | Action::Uninstall), id) =
        &command
    {
        let Some(host) = state.services().and_then(|runtime| runtime.extensions()) else {
            state.update(|app| app.show_error("Extensions are not available"));
            return;
        };
        match action {
            Action::Enable => host.set_enabled(state, id, true),
            Action::Disable => host.set_enabled(state, id, false),
            _ => host.uninstall(state, id),
        }
        return;
    }
    if let Command::Act(action @ (Action::Pin | Action::Unpin | Action::Rollback), id) = &command {
        match state.services().and_then(|runtime| runtime.extensions()) {
            Some(host) if *action == Action::Rollback => host.roll_back(state, id),
            Some(host) => host.set_pinned(state, id, *action == Action::Pin),
            None => state.update(|app| app.show_error("Extensions are not available")),
        }
        return;
    }
    if let Command::Act(Action::Install | Action::Update, id) = &command {
        match state.services().and_then(|runtime| runtime.extensions()) {
            Some(host) => host.install(state, id),
            None => state.update(|app| app.show_error("Extensions are not available")),
        }
        return;
    }
    let force = matches!(command, Command::Refresh);
    let selected = match &command {
        Command::Select(id) => Some(id.clone()),
        _ => None,
    };
    state.update(|app| {
        let ui = &mut app.extensions_ui;
        match command {
            Command::Select(id) => {
                ui.selected = Some(id);
                ui.tab = DetailTab::Details;
                ui.confirming = None;
            }
            Command::SetTab(tab) => ui.tab = tab,
            Command::ClearSearch => ui.search.clear(),
            Command::CancelInstall => ui.confirming = None,
            // Reloading arrives with the extension manager; the rest was handled above.
            Command::Act(..) | Command::Import | Command::Refresh => {}
        }
    });
    if force && let Some(host) = state.services().and_then(|runtime| runtime.extensions()) {
        host.refresh_registry(state, true);
    }
    // A registry extension's README, changelog and contributions come from its
    // details file, which is fetched when its page is opened.
    if let Some(id) = selected
        && let Some(host) = state.services().and_then(|runtime| runtime.extensions())
    {
        host.load_details(state, &id);
    }
}

/// The page was opened from the title bar: fetch the newest index once per run, so
/// a search can offer what is not installed.
pub fn opened(state: &AppContext) {
    if let Some(host) = state.services().and_then(|runtime| runtime.extensions()) {
        host.refresh_registry(state, false);
    }
}

pub(crate) fn import_package(state: &AppContext) {
    let Some(host) = state.services().and_then(|runtime| runtime.extensions()) else {
        state.update(|app| app.show_error("Extensions are not available"));
        return;
    };
    if let Some(package) = crate::infrastructure::file_dialogs::pick_extension_package() {
        host.import(state, &package);
    }
}

/// "Find an extension for this file": open the Extensions page on what the registry
/// offers for the current file's type, or say that it offers nothing.
pub(crate) fn find_for_active_file(state: &AppContext) {
    let Some(host) = state.services().and_then(|runtime| runtime.extensions()) else {
        state.update(|app| app.show_error("Extensions are not available"));
        return;
    };
    let name = state
        .get()
        .workspace
        .active_path()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned());
    let Some(name) = name else {
        state.update(|app| app.show_toast("Open a file first."));
        return;
    };
    host.find_for_file(state, &name);
}

pub fn render(
    pane: crate::domain::identity::PaneId,
    rect: UiRect,
    state: AppContext,
    id: UiId,
    focus: UiFocusHandle,
) -> Element {
    crate::ui::extensions_page::render(rect, binding_in(&state, Some(pane)), id, focus)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::extensions_binding::{ExtensionsUiState, Frame};
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Arc;

    fn texts(session: &UiSession) -> Vec<String> {
        session
            .tree()
            .nodes()
            .iter()
            .filter_map(|node| node.text.as_deref().map(str::to_owned))
            .collect()
    }

    /// Every tab and every sample extension draws at several sizes.
    #[test]
    fn every_tab_and_extension_renders() {
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let frame = FRAME.clone();
        let tabs = [
            DetailTab::Details,
            DetailTab::Contributions,
            DetailTab::Changelog,
        ];
        for (width, height) in [(1280.0, 800.0), (900.0, 600.0), (640.0, 420.0)] {
            let rect = UiRect::new(0.0, 0.0, width, height);
            for entry in &frame.installed {
                for tab in tabs {
                    let id = entry.id.clone();
                    let view: AppView = Arc::new(move |cx| {
                        let ui = cx.state_with({
                            let id = id.clone();
                            move || ExtensionsUiState {
                                tab,
                                selected: Some(id.clone()),
                                ..Default::default()
                            }
                        });
                        let search = cx.use_stable_id();
                        let focus = cx.focus_handle(search.clone());
                        let binding = Binding::new(StateAccess::from(ui), || FRAME.clone(), |_| {});
                        crate::ui::extensions_page::render(rect, binding, search, focus)
                    });
                    let mut session = UiSession::new();
                    session.render_view(&view, rect, UiScale::ONE);
                    let nodes = session.tree().nodes();
                    let selected = nodes
                        .iter()
                        .find(|node| {
                            node.semantics.as_ref().is_some_and(|semantics| {
                                semantics.role == lgui::core::SemanticRole::Tab
                                    && semantics.state.selected
                            })
                        })
                        .expect("the selected detail tab");
                    assert!(selected.style.fill.is_none());
                    let edge = nodes
                        .iter()
                        .find(|node| {
                            node.parent.as_ref() == Some(&selected.id)
                                && node.style.fill == Some(crate::ui::theme::c().accent)
                        })
                        .expect("the selected tab bottom edge");
                    assert_eq!(edge.layout_rect.bottom, selected.layout_rect.bottom);
                    assert_eq!(edge.layout_rect.height(), 2.0);
                    assert_eq!(edge.hit_rect.width(), 0.0);
                    // A narrow pane may shorten the title with an ellipsis.
                    let shown = texts(&session);
                    assert!(
                        width < 900.0 || shown.iter().any(|text| text.contains(&entry.name)),
                        "{} missing at {width}x{height} in {tab:?}",
                        entry.name
                    );
                }
            }
        }
    }

    /// The Available list offers installing; what the install asks for is shown when
    /// confirming, and an install in progress says so.
    #[test]
    fn available_extensions_offer_installing_and_say_what_it_asks_for() {
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let mut frame = FRAME.clone();
        let mut offered = frame.installed[0].clone();
        offered.id = "loog.lsp.pyright".into();
        offered.name = "Pyright Language Server".into();
        offered.installed = None;
        frame.available = vec![offered];
        frame.asks.insert(
            "loog.lsp.pyright".into(),
            vec!["Run programs on your computer, such as a language server".into()],
        );
        frame.registry.loaded = true;
        let rect = UiRect::new(0.0, 0.0, 1280.0, 800.0);
        let shown = |confirming: bool, installing: bool| {
            let mut frame = frame.clone();
            if installing {
                frame.registry.installing = vec!["loog.lsp.pyright".into()];
            }
            let view: AppView = Arc::new(move |cx| {
                let ui = cx.state_with(move || ExtensionsUiState {
                    search: crate::ui::components::input::InputState::new("pyright"),
                    selected: Some("loog.lsp.pyright".into()),
                    confirming: confirming.then(|| "loog.lsp.pyright".to_owned()),
                    ..Default::default()
                });
                let search = cx.use_stable_id();
                let focus = cx.focus_handle(search.clone());
                let frame = frame.clone();
                let binding = Binding::new(StateAccess::from(ui), move || frame.clone(), |_| {});
                crate::ui::extensions_page::render(rect, binding, search, focus)
            });
            let mut session = UiSession::new();
            session.render_view(&view, rect, UiScale::ONE);
            texts(&session)
        };
        let has = |texts: &[String], wanted: &str| texts.iter().any(|text| text.contains(wanted));

        let plain = shown(false, false);
        assert!(has(&plain, "Pyright Language Server"));
        assert!(!has(&plain, "Browse"), "the filter chips are gone");
        assert!(!has(&plain, "Refresh") && !has(&plain, "Import Extension"));
        assert!(has(&plain, "Not installed"));
        assert!(has(&plain, "Install"));
        assert!(!has(&plain, "Accept and install"));
        assert!(
            !has(&plain, "Run programs"),
            "asked only once the user presses Install"
        );

        let confirming = shown(true, false);
        assert!(has(&confirming, "Accept and install"));
        assert!(has(&confirming, "Cancel"));
        assert!(has(&confirming, "Installing this lets it"));
        assert!(has(&confirming, "Run programs on your computer"));

        let busy = shown(false, true);
        assert!(has(&busy, "Installing…"));
    }

    /// An installed extension can be kept at its version and sent back to the one before.
    #[test]
    fn an_installed_extension_can_be_pinned_and_sent_back() {
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let rect = UiRect::new(0.0, 0.0, 1280.0, 800.0);
        let shown = |pinned: bool, previous: Option<&str>, bundled: bool| {
            let mut frame = FRAME.clone();
            let id = frame.installed[0].id.clone();
            let installed = frame.installed[0].installed.as_mut().unwrap();
            installed.pinned = pinned;
            // A pinned extension is not offered an update.
            installed.update = None;
            installed.previous = previous.map(str::to_owned);
            installed.bundled = bundled;
            let view: AppView = Arc::new(move |cx| {
                let ui = cx.state_with({
                    let id = id.clone();
                    move || ExtensionsUiState {
                        selected: Some(id.clone()),
                        ..Default::default()
                    }
                });
                let search = cx.use_stable_id();
                let focus = cx.focus_handle(search.clone());
                let frame = frame.clone();
                let binding = Binding::new(StateAccess::from(ui), move || frame.clone(), |_| {});
                crate::ui::extensions_page::render(rect, binding, search, focus)
            });
            let mut session = UiSession::new();
            session.render_view(&view, rect, UiScale::ONE);
            texts(&session)
        };
        let has = |texts: &[String], wanted: &str| texts.iter().any(|text| text.contains(wanted));
        let plain = shown(false, Some("0.9.0"), false);
        assert!(has(&plain, "Pin Version"));
        assert!(has(&plain, "Go Back to 0.9.0"));
        let pinned = shown(true, None, false);
        assert!(has(&pinned, "Unpin"));
        assert!(has(&pinned, "Pinned"));
        assert!(!has(&pinned, "Go Back"));
        // What ships with Loog is not managed here.
        let bundled = shown(false, Some("0.9.0"), true);
        assert!(!has(&bundled, "Pin Version") && !has(&bundled, "Go Back"));
    }

    /// With nothing installed the page invites a search, and a search that finds
    /// nothing says why when the registry could not be read.
    #[test]
    fn an_empty_page_invites_a_search_and_an_unread_registry_says_so() {
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let rect = UiRect::new(0.0, 0.0, 1000.0, 700.0);
        let shown = |query: &'static str, frame: Frame| {
            let view: AppView = Arc::new(move |cx| {
                let ui = cx.state_with(move || ExtensionsUiState {
                    search: crate::ui::components::input::InputState::new(query),
                    ..Default::default()
                });
                let search = cx.use_stable_id();
                let focus = cx.focus_handle(search.clone());
                let frame = frame.clone();
                let binding = Binding::new(StateAccess::from(ui), move || frame.clone(), |_| {});
                crate::ui::extensions_page::render(rect, binding, search, focus)
            });
            let mut session = UiSession::new();
            session.render_view(&view, rect, UiScale::ONE);
            texts(&session)
        };
        let has = |texts: &[String], wanted: &str| texts.iter().any(|text| text.contains(wanted));
        let invited = shown("", Frame::default());
        assert!(has(&invited, "No extensions installed") && has(&invited, "Import Extension"));
        let unread = shown("go", Frame::default());
        assert!(has(&unread, "has not been read"));
        let mut failed = Frame::default();
        failed.registry.problem = Some("offline".into());
        assert!(has(&shown("go", failed), "Could not reach"));
        let mut loaded = Frame::default();
        loaded.registry.loaded = true;
        assert!(has(&shown("go", loaded), "No extension matches"));
    }

    /// Draws the page to PNG files in `LOOG_PREVIEW_DIR`, to look at the layout.
    /// Run on purpose: `cargo test preview_png -- --ignored`.
    #[test]
    #[ignore]
    fn preview_png() {
        use crate::ui::test_support::TestSurface;
        use lgui::assets::RenderResources;
        use lgui::assets::icons::IconRegistration;
        use lgui::core::PhysicalRect;
        use lgui::renderer::{FrameInfo, FrameReason};

        let Ok(dir) = std::env::var("LOOG_PREVIEW_DIR") else {
            return;
        };
        let context = ApplicationContext::empty(Default::default());
        context.resources().provide(IconRegistration(Arc::new(
            crate::app::bootstrap::svg_icons(),
        )));
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let (width, height) = (1280.0_f32, 800.0_f32);
        let rect = UiRect::new(0.0, 0.0, width, height);
        let mut packages = crate::app::extensions::ExtensionService::new(
            std::env::temp_dir().join("loog-icon-preview"),
        );
        let samples =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/extensions/packages");
        packages
            .load_package(&samples.join("loog-midnight"))
            .unwrap();
        packages
            .load_package(&samples.join("loog-properties"))
            .unwrap();
        let packages = installed_frame(&packages);
        let shots = [
            ("installed-details", "acme.weave", DetailTab::Details),
            ("installed-contrib", "acme.weave", DetailTab::Contributions),
            ("failed", "acme.lint", DetailTab::Details),
            ("themes", "acme.night", DetailTab::Contributions),
            ("package-theme", "loog.midnight", DetailTab::Details),
            ("package-language", "loog.properties", DetailTab::Details),
            ("package-changelog", "loog.midnight", DetailTab::Changelog),
        ];
        for (name, id, tab) in shots {
            let entries = if id.starts_with("loog.") {
                packages.clone()
            } else {
                FRAME.clone()
            };
            let mut app = crate::app::state::AppState::new();
            app.workspace.open_extensions();
            app.extensions_ui.selected = Some(id.to_owned());
            app.extensions_ui.tab = tab;
            let preview = crate::app::test_support::SavingUi::new(app);
            preview
                .runtime
                .install_markdown(crate::app::markdown_service::MarkdownService::new(
                    preview.state.clone(),
                    preview.tasks.application(),
                    Arc::new(super::markdown_tests::Clipboard::default()),
                ));
            let documents = preview.runtime.markdown().unwrap();
            let document_view = preview.state.get().workspace.active().unwrap();
            let preview_state = preview.state.clone();
            let view: AppView = Arc::new(move |cx| {
                let ui = StateAccess::project(
                    preview_state.model(),
                    |app| &app.extensions_ui,
                    |app| &mut app.extensions_ui,
                );
                let search = cx.use_stable_id();
                let focus = cx.focus_handle(search.clone());
                let entries = entries.clone();
                let documents = documents.clone();
                let binding = Binding::new(ui, move || entries.clone(), |_| {}).with_documentation(
                    move |entry, tab| {
                        entry.documentation(tab).map(|document| {
                            documents.bind_extension_card(
                                document_view,
                                0,
                                &entry.id,
                                tab,
                                document,
                            )
                        })
                    },
                );
                crate::ui::extensions_page::render(rect, binding, search, focus)
            });
            let mut session = UiSession::new();
            session.render_view(&view, rect, UiScale::ONE);
            if id.starts_with("loog.") {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                loop {
                    preview.tasks.run_all();
                    // SavingUi owns a separate session, so deliver its repaint here.
                    session.invalidate_all();
                    session.render_view(&view, rect, UiScale::ONE);
                    if session.tree().scene().image_requests().iter().any(|request| matches!(request.source(), lgui::core::UiImageSource::Bytes { key, .. } if key.starts_with("markdown-png-"))) { break; }
                    assert!(
                        std::time::Instant::now() < deadline,
                        "Markdown preview {name} did not render: {:?}",
                        texts(&session)
                    );
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
            let scene = session.tree().scene();
            let mut surface = TestSurface::new_opaque(64 << 20);
            let viewport = PhysicalRect::new(0, 0, width as i32, height as i32);
            let damage = [viewport];
            let frame = FrameInfo::new(
                viewport,
                &damage,
                UiScale::ONE,
                FrameReason::SceneChange,
                true,
            );
            lgui::assets::backend::with_render_resources(&context, RenderResources::new(), || {
                surface.draw(&scene, &frame).expect("draw the page")
            });
            let mut rgba = surface.pixels().to_vec();
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            std::fs::create_dir_all(&dir).unwrap();
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                &rgba,
                width as u32,
                height as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
            preview.runtime.clear_markdown();
        }
    }

    #[test]
    fn package_artwork_uses_device_sized_thumbnails_in_the_list_and_detail() {
        let mut service = crate::app::extensions::ExtensionService::new(
            std::env::temp_dir().join("loog-icon-scene"),
        );
        let samples =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/extensions/packages");
        service
            .load_package(&samples.join("loog-midnight"))
            .unwrap();
        service
            .load_package(&samples.join("loog-properties"))
            .unwrap();
        let entries = installed_frame(&service);
        let image = entries
            .installed
            .iter()
            .find(|entry| entry.id == "loog.midnight")
            .unwrap()
            .icon_image
            .as_ref()
            .unwrap();
        let key = format!("extension-icon-{:016x}", image.identity);
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let rect = UiRect::new(0.0, 0.0, 1280.0, 800.0);
        let view: AppView = Arc::new(move |cx| {
            let ui = cx.state_with(|| ExtensionsUiState {
                selected: Some("loog.midnight".to_owned()),
                ..Default::default()
            });
            let search = cx.use_stable_id();
            let focus = cx.focus_handle(search.clone());
            let entries = entries.clone();
            crate::ui::extensions_page::render(
                rect,
                Binding::new(StateAccess::from(ui), move || entries.clone(), |_| {})
                    .with_icon_thumbnail(icon_thumbnail),
                search,
                focus,
            )
        });
        let mut session = UiSession::new();
        for (scale, expected) in [(0.8, [14, 51]), (1.25, [23, 80])] {
            session.render_view(&view, rect, UiScale::new(scale));
            let requests = session.tree().scene().image_requests();
            assert_eq!(requests.len(), 3, "two list icons and one detail icon");
            let mut sizes = Vec::new();
            for request in requests {
                let lgui::core::UiImageSource::Bytes {
                    key: source,
                    version,
                    bytes,
                } = request.source()
                else {
                    continue;
                };
                if source != &key {
                    continue;
                }
                let decoded = image::load_from_memory(bytes).unwrap().into_rgba8();
                assert_eq!(decoded.width(), decoded.height());
                assert_eq!(*version, u64::from(decoded.width()));
                assert!(decoded.pixels().any(|pixel| (1..255).contains(&pixel[3])));
                sizes.push(decoded.width());
            }
            sizes.sort_unstable();
            assert_eq!(sizes, expected);
        }
    }

    #[test]
    fn an_extension_with_an_update_offers_it_in_its_detail() {
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let rect = UiRect::new(0.0, 0.0, 1280.0, 800.0);
        let view: AppView = Arc::new(move |cx| {
            let ui = cx.state_with(|| ExtensionsUiState {
                selected: Some("acme.weave".to_owned()),
                ..Default::default()
            });
            let search = cx.use_stable_id();
            let focus = cx.focus_handle(search.clone());
            let binding = Binding::new(StateAccess::from(ui), || FRAME.clone(), |_| {});
            crate::ui::extensions_page::render(rect, binding, search, focus)
        });
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        let shown = texts(&session);
        assert!(shown.iter().any(|text| text.contains("Update to 0.5.0")));
        assert!(!shown.iter().any(|text| text == "Marketplace"));
    }

    #[test]
    fn an_empty_install_invites_importing() {
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let rect = UiRect::new(0.0, 0.0, 900.0, 600.0);
        let view: AppView = Arc::new(move |cx| {
            let ui = cx.state_with(ExtensionsUiState::default);
            let search = cx.use_stable_id();
            let focus = cx.focus_handle(search.clone());
            let binding = Binding::new(StateAccess::from(ui), Frame::default, |_| {});
            crate::ui::extensions_page::render(rect, binding, search, focus)
        });
        let mut session = UiSession::new();
        session.render_view(&view, rect, lgui::core::UiScale::ONE);
        assert!(
            texts(&session)
                .iter()
                .any(|text| text == "No extensions installed")
        );
    }

    #[test]
    fn the_empty_page_offers_import_and_dispatches_it_while_a_list_has_no_footer() {
        use lgui::core::{InputEvent, Point, PointerButton, PointerData};
        use std::sync::Mutex;

        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let rect = UiRect::new(0.0, 0.0, 900.0, 600.0);
        for empty in [false, true] {
            let commands = Arc::new(Mutex::new(Vec::new()));
            let output = commands.clone();
            let view: AppView = Arc::new(move |cx| {
                let ui = cx.state_with(ExtensionsUiState::default);
                let search = cx.use_stable_id();
                let focus = cx.focus_handle(search.clone());
                let output = output.clone();
                let binding = Binding::new(
                    StateAccess::from(ui),
                    move || {
                        if empty {
                            Frame::default()
                        } else {
                            FRAME.clone()
                        }
                    },
                    move |command| output.lock().unwrap().push(command),
                );
                crate::ui::extensions_page::render(rect, binding, search, focus)
            });
            let mut session = UiSession::new();
            session.render_view(&view, rect, UiScale::ONE);
            assert!(
                !texts(&session)
                    .iter()
                    .any(|text| text == "Open extensions folder")
            );
            let node = session.tree().nodes().iter().find(|node| {
                node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some("Import Extension")
            });
            if !empty {
                assert!(node.is_none(), "a list has no footer buttons");
                continue;
            }
            let node = node.expect("an import button with no installed extensions");
            let button = session.tree().hit_for_id(&node.id).unwrap().rect;
            let point = Point::new(
                (button.left + button.right) / 2.0,
                (button.top + button.bottom) / 2.0,
            );
            for input in [
                InputEvent::PointerDown {
                    pointer: PointerData::mouse(point),
                    button: PointerButton::Left,
                },
                InputEvent::PointerUp {
                    pointer: PointerData::mouse(point),
                    button: PointerButton::Left,
                },
            ] {
                session.dispatch_input(
                    input,
                    &context,
                    &lgui::window::WindowId::new("extensions-import-test"),
                );
                session.render_view(&view, rect, UiScale::ONE);
            }
            assert_eq!(*commands.lock().unwrap(), [Command::Import]);
        }
    }
}
