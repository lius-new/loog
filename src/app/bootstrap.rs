use super::shell;
use crate::app::window as window_geometry;
use crate::infrastructure::{launch, single_instance};
use crate::ui;
use crate::ui::file_icons;
use lgui::icons::SvgIconRegistry;
use lgui::prelude::*;
use lgui::{WinitApplication, WinitWindowIcon, WinitWindowOptions};

pub(crate) fn run() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "editor-bench")]
    let benchmark = super::editor_bench::Bench::from_env()?;
    #[cfg(feature = "editor-bench")]
    let profile = benchmark
        .as_ref()
        .map(|_| super::editor_bench::create_profile())
        .transpose()?;
    #[cfg(not(feature = "editor-bench"))]
    let profile = None;
    if let Some(profile) = profile {
        #[cfg(feature = "editor-bench")]
        if let Some(bench) = &benchmark {
            bench.prepare_profile(&profile)?;
        }
        crate::infrastructure::user_paths::set_isolated_profile(profile)?;
    }
    #[cfg(feature = "editor-bench")]
    let benchmarking = if let Some(bench) = &benchmark {
        launch::init([
            std::ffi::OsString::from("--new-window"),
            bench.fixture().as_os_str().to_owned(),
        ]);
        true
    } else {
        false
    };
    #[cfg(not(feature = "editor-bench"))]
    let benchmarking = false;
    if !benchmarking {
        launch::init(std::env::args_os().skip(1));
    }
    // Files for a window that is already running open there, as tabs.
    if !benchmarking
        && single_instance::start(launch::forwardable()) == single_instance::Startup::Forwarded
    {
        return Ok(());
    }
    #[cfg(windows)]
    prefer_retained_software_frames();
    crate::infrastructure::language_packs::initialize();
    crate::infrastructure::diff_spool::install();
    let native_window_options = native_window_options()?;
    // A package theme in use draws from the first frame on, before packages load.
    crate::app::theme_cache::restore();
    let settings = crate::infrastructure::settings_filesystem::load();
    let window_options = window_geometry::restore_options(
        WindowOptions::new("loog")
            .text_rendering(ui::theme::text_rendering(settings.theme))
            .title(if benchmarking {
                "Loog Editor Benchmark"
            } else {
                "Loog"
            })
            .size(Size::new(900.0, 600.0))
            // Frameless: we render our own custom title bar (see ui/titlebar.rs).
            .native_titlebar(false)
            // Windows 11 DWM rounded corners.
            .corner_radius(8)
            .on_close_requested(window_geometry::handle_close_requested)
            .with_platform_options(native_window_options),
    );
    let window_options =
        window_options.scale_preference(window_geometry::scale_preference(settings.ui_scale));

    let application = Application::with_backend(WinitApplication::new(GraphicsPreference::Auto))
        .font_families(ui::fonts::SANS_FAMILIES)
        .svg_icons(svg_icons())
        .provide(RendererKind::Skia(GraphicsPreference::Auto))
        .memory_options(MemoryOptions::unbounded(
            ImageCachePolicy::WhileVisible,
            false,
        ))
        .window_options(window_options);
    #[cfg(feature = "editor-bench")]
    let application = {
        use lgui::diagnostics::DiagnosticsApplicationExt;
        match &benchmark {
            Some(bench) => application
                .provide(bench.clone())
                .diagnostics_sink(bench.clone()),
            None => application,
        }
    };
    #[cfg(all(feature = "editor-bench", windows))]
    let _no_activation = benchmarking
        .then(super::editor_bench_activation::NoActivation::install)
        .transpose()?;
    application.run(shell::app)?;
    #[cfg(feature = "editor-bench")]
    if let Some(bench) = benchmark {
        bench.outcome()?;
    }
    // "Restart to update" closed the window; the installer replaces Loog now
    // that its files are no longer in use.
    if !benchmarking {
        crate::infrastructure::update::run_pending_installer();
    }
    Ok(())
}

/// Keep one native back buffer per Windows window. Repainting a moving editor
/// then traverses the damaged text once instead of walking it again for each strip.
#[cfg(windows)]
fn prefer_retained_software_frames() {
    // This is the presentation selector exposed by the pinned LGUI version.
    const STRIP_PRESENT: &str = "LGUI_STRIP_PRESENT";
    if std::env::var_os(STRIP_PRESENT).is_none() {
        // SAFETY: Updating the current process's environment is thread-safe on Windows.
        unsafe { std::env::set_var(STRIP_PRESENT, "0") };
    }
}

pub(crate) fn svg_icons() -> SvgIconRegistry {
    let rings = SvgIconRegistry::new();
    let rings = base_icons(rings);
    let rings = terminal_icons(rings);
    let rings = chrome_icons(rings);
    let rings = symbol_icons(rings);
    let rings = git_icons(rings);
    file_icons::register(window_icons(rings))
}

fn base_icons(rings: SvgIconRegistry) -> SvgIconRegistry {
    // Codicons are drawn on a 16px grid; render them at theme::ICON_SIZE
    // so their 1px strokes land on whole pixels.
    rings
            .with_icon(
                ui::components::loading_indicator::ICON_KEY,
                ui::components::loading_indicator::SVG,
            )
            .with_icon("layout-view", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" d="M2 2.5h12v11H2zM5.5 2.5v11M5.5 10h8.5"/></svg>"#)
            .with_icon(
                ui::terminal::header::CHEVRON_DOWN_ICON,
                ui::terminal::header::CHEVRON_DOWN_SVG,
            )
            .with_icon(
                ui::terminal::header::SEARCH_ICON,
                ui::terminal::header::SEARCH_SVG,
            )
            .with_icon("layout-eye", icondata::LuEye)
            .with_icon("layout-eye-off", icondata::LuEyeOff)
            .with_icon("panel-left", icondata::VsLayoutSidebarLeft)
            .with_icon("panel-right", icondata::VsLayoutSidebarRight)
            .with_icon("panel-bottom", icondata::VsLayoutPanel)
            .with_icon("git-commit", icondata::VsGitCommit)
            .with_icon("output", icondata::VsOutput)
            .with_icon("filter", icondata::VsFilter)
            .with_icon("problem-error", icondata::VsError)
            .with_icon("check", icondata::VsCheck)
            .with_icon("image-background", icondata::VsColorMode)
            .with_icon("copy", icondata::VsCopy)
            .with_icon("enter", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" d="M13 3v6H3m4-4L3 9l4 4"/></svg>"#)
            .with_icon("terminal", icondata::VsTerminal)
            // Bottom-panel tabs: one outline family (Lucide) so the four share
            // stroke weight and none carries a frame the others lack.
            .with_icon("panel-terminal", icondata::LuTerminal)
            .with_icon("panel-commits", icondata::LuGitCommitHorizontal)
            .with_icon("panel-output", icondata::LuScrollText)
            .with_icon("panel-problems", icondata::LuCircleAlert)
            .with_icon("terminal-stop", icondata::VsDebugStop)
            .with_icon("terminal-split", icondata::VsSplitHorizontal)
            .with_icon("terminal-more", icondata::VsEllipsis)
}

fn terminal_icons(rings: SvgIconRegistry) -> SvgIconRegistry {
    rings
            // Four bare corners pointing out (maximize) or in (restore), with no
            // inner frame, as in the design.
            .with_icon("terminal-maximize", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10"/></svg>"#)
            .with_icon("terminal-restore", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" d="M6 2.5V6H2.5M10 2.5V6h3.5M13.5 10H10v3.5M2.5 10H6v3.5"/></svg>"#)
            .with_icon("terminal-minimize", icondata::VsChromeMinimize)
            .with_icon("terminal-list", icondata::VsListFlat)
            .with_icon("terminal-purpose", icondata::VsTag)
            .with_icon("plus", icondata::VsAdd)
            .with_icon("keymap-edit", icondata::VsEdit)
            .with_icon("chevron-down", icondata::VsChevronDown)
            .with_icon("chevron-up", icondata::VsChevronUp)
            .with_icon("chevron-left", icondata::VsChevronLeft)
            .with_icon("chevron-right", icondata::VsChevronRight)
}

fn chrome_icons(rings: SvgIconRegistry) -> SvgIconRegistry {
    rings
        .with_icon("explorer", icondata::VsLayers)
        .with_icon("settings", icondata::VsSettingsGear)
        .with_icon("close", icondata::VsClose)
        .with_icon("extensions", icondata::VsExtensions)
        .with_icon("extension-code", icondata::VsCode)
        .with_icon("extension-theme", icondata::VsSymbolColor)
        .with_icon("extension-snippet", icondata::VsSymbolSnippet)
        .with_icon("extension-note", icondata::VsNote)
        .with_icon("extension-tools", icondata::VsTools)
        .with_icon("warning", icondata::VsWarning)
        .with_icon("lock", icondata::VsLock)
        .with_icon(ui::welcome::LOGO_HOOK_ICON, ui::welcome::LOGO_HOOK_SVG)
        .with_icon(ui::welcome::LOGO_WAVE_ICON, ui::welcome::LOGO_WAVE_SVG)
        .with_icon("open-file", icondata::VsFile)
        .with_icon("folder-opened", icondata::VsFolderOpened)
        .with_icon("folder-add", icondata::VsNewFolder)
        .with_icon("menu-keyboard", icondata::VsRecordKeys)
        .with_icon("menu-command", icondata::VsTerminalCmd)
}

fn symbol_icons(rings: SvgIconRegistry) -> SvgIconRegistry {
    rings
        // Codicon's `remove` spans 14 of 16 px and reads wider than
        // `plus` beside it; this one matches the plus visually.
        .with_icon("minus", include_str!("../../assets/icons/minus.svg"))
        .with_icon("source-control", icondata::VsSourceControl)
        .with_icon("arrow-up", icondata::VsArrowUp)
        .with_icon("arrow-down", icondata::VsArrowDown)
        .with_icon("cloud", icondata::VsCloud)
        .with_icon("cloud-upload", icondata::VsCloudUpload)
        .with_icon("cloud-download", icondata::VsCloudDownload)
        .with_icon("info", icondata::VsInfo)
        .with_icon("refresh", icondata::VsRefresh)
        .with_icon("sync", icondata::VsSync)
        .with_icon("search", icondata::VsSearch)
        .with_icon("expand-all", icondata::VsExpandAll)
        .with_icon("sort", icondata::VsSortPrecedence)
        .with_icon("symbol-class", icondata::VsSymbolClass)
        .with_icon("symbol-method", icondata::VsSymbolMethod)
        .with_icon("symbol-field", icondata::VsSymbolField)
        .with_icon("symbol-interface", icondata::VsSymbolInterface)
        .with_icon("symbol-enum", icondata::VsSymbolEnum)
        .with_icon("symbol-enum-member", icondata::VsSymbolEnumMember)
        .with_icon("symbol-variable", icondata::VsSymbolVariable)
        .with_icon("symbol-constant", icondata::VsSymbolConstant)
        .with_icon("symbol-namespace", icondata::VsSymbolNamespace)
        .with_icon("symbol-property", icondata::VsSymbolProperty)
        .with_icon("symbol-struct", icondata::VsSymbolStructure)
        .with_icon("symbol-event", icondata::VsSymbolEvent)
        .with_icon("symbol-operator", icondata::VsSymbolOperator)
        .with_icon("symbol-parameter", icondata::VsSymbolParameter)
        .with_icon("symbol-string", icondata::VsSymbolString)
        .with_icon("symbol-number", icondata::VsSymbolNumeric)
        .with_icon("symbol-boolean", icondata::VsSymbolBoolean)
        .with_icon("symbol-array", icondata::VsSymbolArray)
        .with_icon("symbol-key", icondata::VsSymbolKey)
        .with_icon("symbol-file", icondata::VsSymbolFile)
        .with_icon("symbol-misc", icondata::VsSymbolMisc)
        .with_icon("symbol-heading", icondata::VsSymbolKeyword)
}

fn git_icons(rings: SvgIconRegistry) -> SvgIconRegistry {
    rings
        .with_icon("search-case", icondata::VsCaseSensitive)
        .with_icon("search-word", icondata::VsWholeWord)
        .with_icon("search-regex", icondata::VsRegex)
        .with_icon("search-stop", icondata::VsDebugStop)
        .with_icon("search-clear", icondata::VsClearAll)
        .with_icon("search-filters", icondata::VsEllipsis)
        .with_icon("search-replace", icondata::VsReplace)
        .with_icon("search-replace-all", icondata::VsReplaceAll)
        .with_icon("search-collapse", icondata::VsCollapseAll)
        .with_icon("discard", icondata::VsDiscard)
        .with_icon("go-to-file", icondata::VsGoToFile)
        .with_icon("arrow-left", icondata::VsArrowLeft)
        .with_icon("arrow-right", icondata::VsArrowRight)
        .with_icon("git-stash", icondata::VsGitStash)
        .with_icon("git-stash-apply", icondata::VsGitStashApply)
        .with_icon("git-stash-pop", icondata::VsGitStashPop)
        .with_icon("trash", icondata::VsTrash)
        .with_icon("list-tree", icondata::VsListTree)
        .with_icon("list-flat", icondata::VsListFlat)
        .with_icon("worktree-open", icondata::VsFolderOpened)
        .with_icon("repo", icondata::VsRepo)
        .with_icon("git-commit", icondata::VsGitCommit)
        .with_icon("git-ref-current", icondata::VsTarget)
        .with_icon("git-ref-tag", icondata::VsTag)
        .with_icon("diff", icondata::LuArrowLeftRight)
        .with_icon("diff-link", icondata::LuLink2)
        .with_icon("diff-link-off", icondata::LuLink2Off)
        // No Codicon equivalent yet.
        .with_icon("git-branch", icondata::LuGitBranch)
        .with_icon("command", icondata::LuCommand)
        .with_icon("update-available", icondata::VsArrowCircleDown)
        .with_icon("update-restart", icondata::VsDebugRestart)
        .with_icon("workspace-untrusted", icondata::VsWorkspaceUntrusted)
}

fn window_icons(rings: SvgIconRegistry) -> SvgIconRegistry {
    // Filled caption silhouettes avoid fragile subpixel SVG strokes.
    rings
        .with_icon(
            "window-minimize",
            include_str!("../../assets/icons/window-minimize.svg"),
        )
        .with_icon(
            "window-maximize",
            include_str!("../../assets/icons/window-maximize.svg"),
        )
        .with_icon(
            "window-restore",
            include_str!("../../assets/icons/window-restore.svg"),
        )
        .with_icon(
            "window-close",
            include_str!("../../assets/icons/window-close.svg"),
        )
}

fn native_window_options() -> Result<WinitWindowOptions, Box<dyn std::error::Error>> {
    #[cfg(target_os = "windows")]
    {
        // Match the embedded multi-size executable icon exactly. Winit's runtime
        // RGBA-to-HICON conversion renders differently from the PE icon resource.
        // These pixels are decoded from the same ICO frames by build.rs.
        let small = WinitWindowIcon::from_rgba(
            include_bytes!(concat!(env!("OUT_DIR"), "/app-icon-16.rgba")).to_vec(),
            16,
            16,
        )?;
        let large = WinitWindowIcon::from_rgba(
            include_bytes!(concat!(env!("OUT_DIR"), "/app-icon-32.rgba")).to_vec(),
            32,
            32,
        )?;
        let options = WinitWindowOptions::new().window_icon(small);
        // File drops are handled through WM_DROPFILES by infrastructure::file_drop.
        // Avoid creating an OLE drop target only to revoke it after startup.
        Ok(options.taskbar_icon(large).drag_and_drop(false))
    }

    #[cfg(not(target_os = "windows"))]
    {
        // The 32 px export uses artwork tuned for small sizes, so it is used as is
        // instead of downscaling the 1024 px image.
        let window_pixels = image::load_from_memory_with_format(
            include_bytes!("../../icons/source/app-icon-transparent-32.png"),
            image::ImageFormat::Png,
        )?
        .into_rgba8();
        let window_icon = WinitWindowIcon::from_rgba(window_pixels.into_raw(), 32, 32)?;
        Ok(WinitWindowOptions::new().window_icon(window_icon))
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::file_icons::{CHEVRON_DOWN_ICON, CHEVRON_RIGHT_ICON};

    #[test]
    fn tree_chevrons_do_not_replace_the_applications_own_chevrons() {
        // File icons are registered last, so a shared key would replace the
        // chevron every other panel draws with that key.
        let registry = super::svg_icons();
        for (tree, application) in [
            (CHEVRON_RIGHT_ICON, "chevron-right"),
            (CHEVRON_DOWN_ICON, "chevron-down"),
        ] {
            assert_ne!(tree, application);
            let tree = registry.resolve(tree).expect("tree chevron");
            let application = registry.resolve(application).expect("application chevron");
            assert_ne!(tree, application);
        }
    }
}
