//! Headless rendering hooks shared by the tests of every layer.
//!
//! Tests reach lgui's text environment and software surface only through this
//! module, so the application depends on those hooks in a single place. It lives
//! in `ui` so that both `ui` and `app` tests may use it without breaking the layer
//! direction.

/// The software surface that headless render tests draw into.
pub(crate) use lgui::render_skia::SkiaSoftwareSurface as TestSurface;

/// Installs the Skia text system for a headless test.
pub(crate) fn install_text_environment(
    context: &lgui::application::ApplicationContext,
) -> impl Sized + use<> {
    lgui::backend::install_text_environment(context, lgui::render_skia::skia_text_system_handle())
}
