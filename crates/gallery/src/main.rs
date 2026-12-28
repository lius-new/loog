//! ```text
//! loog-gallery [--page 1..91]
//! loog-gallery --selftest
//! loog-gallery --screenshot out.png [--page N] [--click X,Y] [--at SECONDS]
//! ```

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod tools;

#[cfg(windows)]
fn main() {
    use loog_render::platform::win32::{run, Config, GpuPreference, Material};
    use loog_gallery::Workbench;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let page = value("--page").and_then(|v| v.parse().ok()).unwrap_or(1);
    let app = Workbench::open(page);
    let gpu = GpuPreference::LowPower;

    let result = if has("--selftest") {
        tools::selftest(gpu)
    } else if let Some(path) = value("--screenshot") {
        tools::screenshot(app, path, &args, gpu)
    } else {
        let config = Config {
            title: "Loog 组件工作台",
            width: 1100,
            height: 720,
            gpu,
            background: Material::Opaque,
            max_fps: 60,
            rounded_corners: false,
            background_window: has("--background"),
            remember: Some("workbench"),
            frameless: false,
        };
        run(app, config)
    };
    if let Err(message) = result {
        eprintln!("error: {message}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The native window backend for this platform is not written yet.");
}
