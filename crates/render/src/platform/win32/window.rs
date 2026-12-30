//! Window and event loop. Idle means blocked in the kernel with no timeout.

use super::d3d11::{Gpu, GpuPreference, PresentError, Swapchain};
use super::ffi::*;
use super::gdi::GdiRasterizer;
use super::ime;
use super::clipboard::{self, Chord};
use super::system;
use super::dialogs;
use super::placement::{self, Placement};
use super::shell::{self, TrayIcon};
use crate::desktop::{NewWindow, Request};
use super::uia;
use crate::access::Action;
use super::{private_bytes, FONT};
use crate::engine::{Engine, Viewport};
use crate::input::{Button, Clicks, Event, Key, Modifiers, RawKey, Waker};
use crate::scene::PxRect;
use crate::{App, Cursor, Wake};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct Config {
    pub title: &'static str,
    /// Initial client size in logical pixels.
    pub width: u32,
    pub height: u32,
    pub gpu: GpuPreference,
    pub background: Material,
    /// Most frames presented per second, however fast the display refreshes or
    /// the mouse reports; 0 follows the display. Every frame costs GPU time, so
    /// on a fast panel this decides how hard animations work it.
    pub max_fps: u32,
    /// Keep the rounded corners Windows 11 gives windows. They make the desktop
    /// compositor redraw the window for every frame presented; with square
    /// ones an opaque window that nothing covers can go to the screen on a
    /// hardware overlay instead, which costs the compositor next to nothing.
    pub rounded_corners: bool,
    /// Shows the window off screen without taking focus, for automated tests.
    pub background_window: bool,
    /// The application draws its own title bar; [`App::caption`] says where the
    /// window is dragged.
    pub frameless: bool,
    /// Where the window's place and size are kept between runs, by this name.
    pub remember: Option<&'static str>,
}

/// What shows through where the application draws translucent pixels.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Material {
    /// The window is solid; alpha in the background colour is ignored.
    #[default]
    Opaque,
    /// The desktop shows through unchanged.
    Transparent,
    /// Windows 11 frosted glass (acrylic) behind the window.
    Acrylic,
    /// Windows 11 mica, tinted by the wallpaper.
    Mica,
}

const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_PAINT: u32 = 0x000F;
const WM_SETCURSOR: u32 = 0x0020;
const WM_QUIT: u32 = 0x0012;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_CUT: u32 = 0x0300;
const WM_COPY: u32 = 0x0301;
const WM_PASTE: u32 = 0x0302;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
/// Posted by a [`Waker`] from whichever thread it is on.
const WM_WAKE: u32 = 0x8000 + 1;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const WM_NCCALCSIZE: u32 = 0x0083;
const WM_NCHITTEST: u32 = 0x0084;
const WM_NCMOUSEMOVE: u32 = 0x00A0;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const WM_NCLBUTTONUP: u32 = 0x00A2;
const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
/// What a hit test answers for the maximize button.
const HTMAXBUTTON: usize = 9;
const WM_SETFOCUS: u32 = 0x0007;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_DPICHANGED: u32 = 0x02E0;
const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const INFINITE: u32 = u32::MAX;
/// How long after the last frame to hand memory back to the system.
const TRIM_AFTER: Duration = Duration::from_secs(2);
/// How often to look whether an animating window can be seen.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const WM_MOVE: u32 = 0x0003;
const WM_CLOSE: u32 = 0x0010;
const WM_EXITSIZEMOVE: u32 = 0x0232;

#[link(name = "user32")]
extern "system" {
    fn IsZoomed(hwnd: HWND) -> i32;
    fn IsIconic(hwnd: HWND) -> i32;
    fn SetForegroundWindow(hwnd: HWND) -> i32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
    fn SetWindowTextW(hwnd: HWND, text: *const u16) -> i32;
}
/// Making a new device costs tens of milliseconds, so an application whose
/// effects come and go does not pay it on every pause.
const REBUILD_EVERY: Duration = Duration::from_secs(10);

/// The least time between frames: half as many when saving power.
fn frame_gap(max_fps: u32, power_saving: bool) -> Duration {
    let fps = match (max_fps, power_saving) {
        (0, false) => return Duration::ZERO,
        (0, true) => 30,
        (fps, false) => fps,
        (fps, true) => (fps / 2).max(1),
    };
    Duration::from_secs(1) / fps
}

/// The device and the window's swap chain live and die together.
struct Display {
    swapchain: Swapchain,
    gpu: Gpu,
}

impl Display {
    unsafe fn open(
        preference: GpuPreference,
        hwnd: HWND,
        transparent: bool,
        above: bool,
    ) -> Result<Display, String> {
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        let gpu = Gpu::new(preference)?;
        let width = client.right.max(1) as u32;
        let height = client.bottom.max(1) as u32;
        let swapchain = Swapchain::new(&gpu, hwnd, width, height, transparent, above)?;
        Ok(Display { swapchain, gpu })
    }

    /// A window takes a new flip-model chain only once the old one is really
    /// gone, and Direct3D defers that until the context is flushed.
    fn close(self) {
        let Display { swapchain, mut gpu } = self;
        swapchain.hide();
        drop(swapchain);
        gpu.trim();
    }
}

struct State {
    app: Box<dyn App>,
    engine: Engine,
    /// `None` while minimized for a while, or after the device could not be made.
    display: Option<Display>,
    rebuilt: Option<Instant>,
    /// Shortest time from one frame to the next, and when the next may start.
    frame_gap: Duration,
    /// Frames a second asked for, before any saving; 0 for the display's own.
    max_fps: u32,
    due: Option<Instant>,
    raster: GdiRasterizer,
    preference: GpuPreference,
    hwnd: HWND,
    scale: f32,
    /// How much larger than the system asks the application draws.
    zoom: f32,
    start: Instant,
    /// The display a rebuild is replacing, still on screen.
    retired: Option<Display>,
    /// Which side of the window's contents the current chain is composed on.
    above: bool,
    minimized: bool,
    dirty: bool,
    /// The frame-latency wait for the next present has already been consumed.
    ready: bool,
    presented_since_trim: bool,
    /// When the window was last drawn or minimized. Trimming counts from here
    /// rather than from the last wake-up: other programs' messages wake the
    /// loop often enough to put it off for good.
    drawn_at: Instant,
    tracking_mouse: bool,
    transparent: bool,
    cursor: Cursor,
    clicks: Clicks,
    /// Buttons that are down, a bit each, and where the pointer last was.
    held: u8,
    pointer: (f32, f32),
    /// The first half of a character outside the basic plane.
    high_surrogate: u16,
    /// Where the input method was last told text is typed; off when `None`.
    text_input: Option<PxRect>,
    /// A wake-up has been posted and not yet handled.
    woken: Arc<AtomicBool>,
    /// Assistive technology has asked about this window.
    accessible: bool,
    /// Asked of the desktop and not yet done: the run loop does it, holding
    /// nothing, since dialogs and menus block and send messages meanwhile.
    pending: Vec<Request>,
    /// The tray's menu was asked for.
    menu_wanted: bool,
    tray: Option<TrayIcon>,
    /// An icon put there only to carry a notification.
    notice: Option<TrayIcon>,
    config: Config,
    /// Where the window was when last neither maximized nor minimized.
    place: Option<Placement>,
    /// Whether others hid the window when last looked, and when that was.
    covered: (bool, Option<Instant>),
}

impl State {
    /// Takes in what the system asks of programs, redrawing if it changed.
    fn follow_system(&mut self) {
        let now = system::read();
        if now != self.engine.preferences {
            self.engine.preferences = now;
            self.frame_gap = frame_gap(self.max_fps, now.power_saving);
            self.engine.invalidate();
            self.dirty = true;
        }
    }

    fn event(&mut self, event: Event) {
        self.dirty |= self.app.event(event);
    }

    /// Brings the snapshot assistive technology reads up to date.
    fn describe(&self) {
        if self.accessible {
            let mut nodes = Vec::new();
            self.app.access(&mut nodes);
            uia::publish(self.hwnd, nodes, self.scale);
        }
    }

    /// Whether other windows hide this one; looks twice a second at most.
    fn covered(&mut self) -> bool {
        let (was, looked) = self.covered;
        if looked.is_some_and(|at| at.elapsed() < LOOK_EVERY) {
            return was;
        }
        let now = placement::covered(self.hwnd);
        if was && !now {
            // What was not drawn meanwhile.
            self.dirty = true;
        }
        self.covered = (now, Some(Instant::now()));
        now
    }

    /// Notes where the window is, if that is worth remembering.
    fn note_place(&mut self) {
        let (zoomed, iconic) = unsafe { (IsZoomed(self.hwnd) != 0, IsIconic(self.hwnd) != 0) };
        if iconic {
            return;
        }
        if zoomed {
            if let Some(place) = &mut self.place {
                place.maximized = true;
            }
            return;
        }
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut r) };
        self.place = Some(Placement { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top, maximized: false });
    }

    /// Returns `true` if a frame was presented.
    fn render(&mut self) -> bool {
        if self.minimized {
            self.dirty = false;
            return false;
        }
        if self.display.is_none() {
            self.open_display();
        }
        // Cleared after opening, so that a failure does not spin.
        self.dirty = false;
        let Some(display) = self.display.as_mut() else {
            return false;
        };
        if display.swapchain.width == 0 || display.swapchain.height == 0 {
            return false;
        }
        if !self.ready {
            display.swapchain.wait();
            self.ready = true;
        }
        let view = Viewport {
            width: display.swapchain.width,
            height: display.swapchain.height,
            scale: self.scale,
        };
        let time = self.start.elapsed().as_secs_f64();
        let began = Instant::now();
        self.engine.stats.private_bytes = private_bytes();
        self.engine.maximized = unsafe { IsZoomed(self.hwnd) } != 0;
        let Some(plan) = self.engine.build(
            self.app.as_mut(),
            &mut self.raster,
            &view,
            time,
            &display.gpu.adapter_name,
        ) else {
            if let Some(text) = self.engine.take_copy() {
                clipboard::put(self.hwnd, || Some(text));
            }
            let cursor = self.engine.cursor();
            self.set_cursor(cursor);
            self.follow_text_input();
            self.describe();
            self.pending.extend(self.engine.take_requests());
            return false;
        };
        let cpu_us = began.elapsed().as_micros() as u32;
        let result = display.swapchain.present(&mut display.gpu, &plan);
        self.engine.stats.cpu_us = cpu_us;
        self.ready = false;
        if let Some(text) = self.engine.take_copy() {
            clipboard::put(self.hwnd, || Some(text));
        }
        self.set_cursor(self.engine.cursor());
        self.follow_text_input();
        self.describe();
        self.pending.extend(self.engine.take_requests());
        match result {
            Ok(()) => {
                if let Some(old) = self.retired.take() {
                    old.close();
                }
                self.engine.atlas.uploads_done();
                self.presented_since_trim = true;
                self.drawn_at = Instant::now();
                self.pace(began);
                true
            }
            Err(PresentError::DeviceLost) => {
                self.rebuild();
                false
            }
            Err(PresentError::Other(message)) => {
                eprintln!("render: {message}");
                self.engine.invalidate();
                false
            }
        }
    }

    /// Keeps a steady beat while frames keep coming, and starts a new one after
    /// a pause or a frame drawn out of turn.
    fn pace(&mut self, began: Instant) {
        if self.frame_gap.is_zero() {
            return;
        }
        let gap = self.frame_gap;
        let beat = self.due.filter(|&due| due <= began && began < due + gap).unwrap_or(began);
        self.due = Some(beat + gap);
    }

    /// Applies the shape the last draw asked for.
    fn set_cursor(&mut self, cursor: Cursor) {
        if cursor != self.cursor {
            self.cursor = cursor;
            // Outside the client area the system keeps its own shapes.
            if self.tracking_mouse {
                show_cursor(cursor);
            }
        }
    }

    /// Turns the input method on and moves it to the caret, or off again, as
    /// the last draw asked.
    fn follow_text_input(&mut self) {
        let wanted = self.engine.text_input();
        if wanted == self.text_input {
            return;
        }
        let was = std::mem::replace(&mut self.text_input, wanted);
        match wanted {
            Some(caret) => {
                if was.is_none() {
                    ime::enable(self.hwnd, true);
                }
                ime::place(self.hwnd, caret);
            }
            None => {
                ime::enable(self.hwnd, false);
                self.dirty |= self.app.compose("", 0);
            }
        }
    }

    fn pointer_down(&mut self, button: Button, wparam: usize, lparam: isize) {
        unsafe { SetCapture(self.hwnd) };
        let (x, y) = self.point(lparam);
        let time = self.start.elapsed().as_secs_f64();
        // SM_CXDOUBLECLK
        let (within, reach) = unsafe {
            (f64::from(GetDoubleClickTime()) / 1e3, GetSystemMetrics(36) as f32 / self.scale)
        };
        let clicks = self.clicks.press(button, time, (x, y), within, reach);
        let mods = modifiers(wparam);
        self.held |= 1 << button as u8;
        self.pointer = (x, y);
        self.event(Event::PointerDown { x, y, button, mods, clicks });
    }

    fn pointer_up(&mut self, button: Button, wparam: usize, lparam: isize) {
        // Keep the capture while another button is still held.
        if wparam & 0x13 == 0 {
            unsafe { ReleaseCapture() };
        }
        let (x, y) = self.point(lparam);
        self.held &= !(1 << button as u8);
        self.event(Event::PointerUp { x, y, button });
    }

    /// Asks to be told when the pointer leaves; `frame` for the part of the
    /// window that is the system's.
    fn track_mouse(&mut self, frame: bool) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            // TME_LEAVE, TME_NONCLIENT
            dwFlags: if frame { 2 | 0x10 } else { 2 },
            hwndTrack: self.hwnd,
            dwHoverTime: 0,
        };
        self.tracking_mouse = unsafe { TrackMouseEvent(&mut track) } != 0;
    }

    /// A message about the frame carries screen coordinates; the same point
    /// as a client message would carry it.
    fn client_lparam(&self, lparam: isize) -> isize {
        let mut p = POINT {
            x: (lparam & 0xffff) as i16 as i32,
            y: ((lparam >> 16) & 0xffff) as i16 as i32,
        };
        unsafe { ScreenToClient(self.hwnd, &mut p) };
        ((p.y as u16 as isize) << 16) | p.x as u16 as isize
    }

    /// Whether the pointer is on the maximize button now. Moving onto it
    /// counts as leaving the client area, though it has not left the window.
    fn over_maximize(&self) -> bool {
        let mut p = POINT { x: 0, y: 0 };
        unsafe {
            if GetCursorPos(&mut p) == 0 || WindowFromPoint(p) != self.hwnd {
                return false;
            }
            ScreenToClient(self.hwnd, &mut p);
        }
        self.app.maximize_button(p.x as f32 / self.scale, p.y as f32 / self.scale)
    }

    /// Something else took the mouse, so no release is coming for what is held.
    fn lose_pointer(&mut self) {
        let held = std::mem::take(&mut self.held);
        let (x, y) = self.pointer;
        for button in [Button::Primary, Button::Secondary, Button::Middle] {
            if held & (1 << button as u8) != 0 {
                self.event(Event::PointerUp { x, y, button });
            }
        }
    }

    /// Copy or cut. Returns `false` if the application had nothing to give.
    fn copy(&mut self, cut: bool) -> bool {
        let app = &mut self.app;
        let taken = clipboard::put(self.hwnd, || app.copy(cut));
        self.dirty |= taken;
        taken
    }

    fn paste(&mut self) -> bool {
        let Some(text) = clipboard::get(self.hwnd) else {
            return false;
        };
        let changed = self.app.paste(&text);
        self.dirty |= changed;
        changed
    }

    fn character(&mut self, unit: u16) {
        match unit {
            0xD800..=0xDBFF => self.high_surrogate = unit,
            _ => {
                let high = std::mem::take(&mut self.high_surrogate);
                let units = [high, unit];
                let units = if high == 0 { &units[1..] } else { &units[..] };
                for c in char::decode_utf16(units.iter().copied()).flatten() {
                    if !c.is_control() {
                        self.event(Event::Text(c));
                    }
                }
            }
        }
    }

    fn open_display(&mut self) {
        match unsafe { Display::open(self.preference, self.hwnd, self.transparent, self.above) } {
            Ok(display) => self.display = Some(display),
            Err(message) => eprintln!("render: cannot open the GPU: {message}"),
        }
        self.engine.device_lost();
        self.ready = false;
    }

    fn close_display(&mut self) {
        for display in [self.retired.take(), self.display.take()].into_iter().flatten() {
            display.close();
        }
    }

    /// A fresh device and chain. The old ones stay on screen until the new
    /// have shown a frame.
    fn rebuild(&mut self) {
        if let Some(old) = self.retired.take() {
            old.close();
        }
        self.retired = self.display.take();
        // A window holds one composition above its contents and one below.
        self.above = !self.above;
        self.open_display();
        self.rebuilt = Some(Instant::now());
        self.dirty = true;
    }

    fn resize(&mut self, width: u32, height: u32) {
        let Some(display) = self.display.as_mut() else {
            self.dirty = true;
            return;
        };
        match display.swapchain.resize(&display.gpu, width, height) {
            Ok(()) => self.engine.invalidate(),
            Err(PresentError::DeviceLost) => self.rebuild(),
            Err(PresentError::Other(message)) => eprintln!("render: {message}"),
        }
    }

    /// Runs once the window has been quiet for a while.
    fn trim(&mut self) {
        self.engine.shrink();
        self.presented_since_trim = false;
        if self.minimized {
            self.close_display();
            return;
        }
        let Some(display) = self.display.as_mut() else {
            return;
        };
        display.gpu.trim();
        // A see-through window shows the old chain and the new one through each
        // other for a moment, so that one keeps its device until it is minimized.
        if !self.transparent
            && self.rebuilt.map_or(true, |at| at.elapsed() >= REBUILD_EVERY)
            && display.gpu.holds_more_than(self.engine.demand())
        {
            self.rebuild();
        }
    }

    fn point(&self, lparam: isize) -> (f32, f32) {
        let x = (lparam & 0xffff) as i16 as f32;
        let y = ((lparam >> 16) & 0xffff) as i16 as f32;
        (x / self.scale, y / self.scale)
    }

    /// Handles a message; `None` passes it to `DefWindowProc`.
    fn message(&mut self, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
        match msg {
            WM_SIZE => {
                self.minimized = wparam == 1;
                self.note_place();
                if self.minimized {
                    // Not at once: the minimize animation is still showing us.
                    self.presented_since_trim = true;
                    self.drawn_at = Instant::now();
                } else {
                    let width = (lparam & 0xffff) as u32;
                    let height = ((lparam >> 16) & 0xffff) as u32;
                    if width > 0 && height > 0 {
                        self.resize(width, height);
                        // Draw now: the main loop is stuck in the modal size loop.
                        self.render();
                    }
                }
                Some(0)
            }
            WM_PAINT => {
                unsafe {
                    let mut paint: PAINTSTRUCT = std::mem::zeroed();
                    BeginPaint(self.hwnd, &mut paint);
                    EndPaint(self.hwnd, &paint);
                }
                self.engine.invalidate();
                self.render();
                Some(0)
            }
            WM_ERASEBKGND => {
                // Shows where the window has grown past the last frame. A
                // see-through window has nothing to put there.
                if !self.transparent {
                    let mut area = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                    unsafe {
                        GetClientRect(self.hwnd, &mut area);
                        // Color and COLORREF both keep red in the lowest byte.
                        let brush = CreateSolidBrush(self.app.background().0 & 0x00ff_ffff);
                        FillRect(wparam as HANDLE, &area, brush);
                        DeleteObject(brush);
                    }
                }
                Some(1)
            }
            // HTCLIENT
            WM_SETCURSOR if lparam & 0xffff == 1 => {
                show_cursor(self.cursor);
                Some(1)
            }
            WM_MOUSEMOVE => {
                if !self.tracking_mouse {
                    self.track_mouse(false);
                }
                let (x, y) = self.point(lparam);
                self.pointer = (x, y);
                self.event(Event::PointerMove { x, y });
                Some(0)
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                self.tracking_mouse = false;
                if !self.over_maximize() {
                    self.event(Event::PointerLeave);
                }
                // The frame's messages still go to the system.
                (msg == WM_MOUSELEAVE).then_some(0)
            }
            WM_NCMOUSEMOVE if self.config.frameless && wparam == HTMAXBUTTON => {
                self.track_mouse(true);
                let (x, y) = self.point(self.client_lparam(lparam));
                self.pointer = (x, y);
                self.event(Event::PointerMove { x, y });
                // The system shows its layouts from here.
                None
            }
            // Left to the system these would draw and work a classic button.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if self.config.frameless && wparam == HTMAXBUTTON => {
                let at = self.client_lparam(lparam);
                self.pointer_down(Button::Primary, 0, at);
                Some(0)
            }
            WM_NCLBUTTONUP if self.config.frameless && wparam == HTMAXBUTTON => {
                let at = self.client_lparam(lparam);
                self.pointer_up(Button::Primary, 0, at);
                Some(0)
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                let button = match msg {
                    WM_LBUTTONDOWN => Button::Primary,
                    WM_RBUTTONDOWN => Button::Secondary,
                    _ => Button::Middle,
                };
                self.pointer_down(button, wparam, lparam);
                Some(0)
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                let button = match msg {
                    WM_LBUTTONUP => Button::Primary,
                    WM_RBUTTONUP => Button::Secondary,
                    _ => Button::Middle,
                };
                self.pointer_up(button, wparam, lparam);
                Some(0)
            }
            WM_NCCALCSIZE if self.config.frameless && wparam != 0 => {
                // The sides and bottom keep the frame the system gives, for
                // resizing; only the title bar goes.
                let rect = lparam as *mut RECT;
                // SAFETY: with a nonzero wparam, lparam points at the proposed
                // window rectangle.
                unsafe {
                    let top = (*rect).top;
                    DefWindowProcW(self.hwnd, msg, wparam, lparam);
                    // A maximized window hangs over the screen by its frame.
                    let over = if IsZoomed(self.hwnd) != 0 {
                        let dpi = (self.scale / self.zoom * 96.0) as u32;
                        GetSystemMetricsForDpi(33, dpi) + GetSystemMetricsForDpi(92, dpi)
                    } else {
                        0
                    };
                    (*rect).top = top + over;
                }
                Some(0)
            }
            WM_NCHITTEST if self.config.frameless => {
                let hit = unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) };
                // HTCLIENT
                if hit != 1 {
                    return Some(hit);
                }
                let mut p = POINT {
                    x: (lparam & 0xffff) as i16 as i32,
                    y: ((lparam >> 16) & 0xffff) as i16 as i32,
                };
                let mut size = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                unsafe {
                    ScreenToClient(self.hwnd, &mut p);
                    GetClientRect(self.hwnd, &mut size);
                }
                let (x, y) = (p.x as f32 / self.scale, p.y as f32 / self.scale);
                if y < 5.0 && unsafe { IsZoomed(self.hwnd) } == 0 {
                    let width = size.right as f32 / self.scale;
                    // HTTOPLEFT, HTTOPRIGHT, HTTOP
                    return Some(if x < 8.0 { 13 } else if x > width - 8.0 { 14 } else { 12 });
                }
                if self.app.maximize_button(x, y) {
                    return Some(HTMAXBUTTON as isize);
                }
                // HTCAPTION
                Some(if self.app.caption(x, y) { 2 } else { 1 })
            }
            WM_MOUSEHWHEEL | WM_MOUSEWHEEL => {
                // Wheel messages carry screen coordinates.
                let mut p = POINT {
                    x: (lparam & 0xffff) as i16 as i32,
                    y: ((lparam >> 16) & 0xffff) as i16 as i32,
                };
                unsafe { ScreenToClient(self.hwnd, &mut p) };
                let delta = -(((wparam >> 16) & 0xffff) as i16 as f32) / 120.0;
                let (x, y) = (p.x as f32 / self.scale, p.y as f32 / self.scale);
                let mods = modifiers(0);
                self.event(if msg == WM_MOUSEHWHEEL {
                    Event::Sideways { x, y, delta: -delta }
                } else if mods.ctrl {
                    Event::Zoom { x, y, delta: -delta }
                } else if mods.shift {
                    Event::Sideways { x, y, delta }
                } else {
                    Event::Wheel { x, y, delta }
                });
                Some(0)
            }
            // Releases are told only as raw keys; nothing else acts on them.
            0x0101 | 0x0105 => {
                self.dirty |= self.app.raw_key(raw_key(wparam, lparam, false));
                None
            }
            // WM_KILLFOCUS: releases from here on go to another window.
            0x0008 => {
                self.dirty |= self.app.keys_lost();
                None
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                self.dirty |= self.app.raw_key(raw_key(wparam, lparam, true));
                if let Some(key) = Key::from_virtual(wparam as u32) {
                    let mods = modifiers(0);
                    let chord = clipboard::chord(key, mods).filter(|_| !self.app.claims_chord(key, mods));
                    let taken = match chord {
                        Some(Chord::Copy) => self.copy(false),
                        Some(Chord::Cut) => self.copy(true),
                        Some(Chord::Paste) => self.paste(),
                        None => false,
                    };
                    if !taken {
                        self.event(Event::Key { key, mods });
                    }
                }
                // The system still needs Alt combinations, such as Alt+F4.
                (msg == WM_KEYDOWN).then_some(0)
            }
            // What other programs send to ask for the same.
            WM_COPY | WM_CUT => {
                self.copy(msg == WM_CUT);
                Some(0)
            }
            WM_PASTE => {
                self.paste();
                Some(0)
            }
            WM_CAPTURECHANGED => {
                if lparam != self.hwnd as isize {
                    self.lose_pointer();
                }
                Some(0)
            }
            WM_CHAR => {
                self.character(wparam as u16);
                Some(0)
            }
            ime::WM_IME_COMPOSITION => {
                let update = ime::read(self.hwnd, lparam);
                for c in update.committed.chars().filter(|c| !c.is_control()) {
                    self.event(Event::Text(c));
                }
                if let Some((text, caret)) = update.composing {
                    self.dirty |= self.app.compose(&text, caret);
                } else if !update.committed.is_empty() {
                    self.dirty |= self.app.compose("", 0);
                }
                // Not passed on: the default handling would send it as WM_CHAR.
                Some(0)
            }
            ime::WM_IME_ENDCOMPOSITION => {
                self.dirty |= self.app.compose("", 0);
                None
            }
            uia::WM_GETOBJECT if uia::wants(lparam) => {
                // The application gathers more for it from the next frame.
                self.dirty |= !self.accessible;
                self.accessible = true;
                self.describe();
                Some(uia::respond(self.hwnd, wparam, lparam))
            }
            uia::WM_ACCESS_ACTION => {
                // SAFETY: posted only by `uia`, which boxed it.
                let (id, action) = *unsafe { Box::from_raw(wparam as *mut (u64, Action)) };
                self.dirty |= self.app.act(id, action);
                Some(0)
            }
            system::WM_SETTINGCHANGE | system::WM_THEMECHANGED | system::WM_SYSCOLORCHANGE | system::WM_POWERBROADCAST => {
                self.follow_system();
                None
            }
            shell::WM_DROPFILES => {
                let ((x, y), files) = shell::dropped(wparam as HANDLE);
                let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
                if self.app.dropped_paths(x, y, &files) {
                    self.dirty = true;
                } else {
                    self.dirty |= self.app.dropped(x, y, dialogs::read(&files));
                }
                Some(0)
            }
            // From a menu: no control, and no notification code.
            shell::WM_COMMAND if lparam == 0 && wparam >> 16 == 0 => {
                self.dirty |= self.app.menu(wparam as u32);
                Some(0)
            }
            // The icons go while there is still a window to name them by.
            WM_CLOSE => {
                if !self.app.close() {
                    self.dirty = true;
                    return Some(0);
                }
                (self.tray, self.notice) = (None, None);
                None
            }
            shell::WM_TRAY => {
                match lparam as u32 & 0xffff {
                    // A click brings the window back.
                    WM_LBUTTONUP if !self.config.background_window => unsafe {
                        ShowWindow(self.hwnd, 9); // SW_RESTORE
                        SetForegroundWindow(self.hwnd);
                    },
                    WM_RBUTTONUP => self.menu_wanted = true,
                    gone if shell::BALLOON_GONE.contains(&gone) => self.notice = None,
                    _ => {}
                }
                Some(0)
            }
            // The window moved or changed size.
            WM_MOVE | WM_EXITSIZEMOVE => {
                self.note_place();
                None
            }
            WM_WAKE => {
                // Cleared first, so a wake-up during the handling posts again.
                self.woken.store(false, Ordering::Release);
                self.event(Event::Woken);
                Some(0)
            }
            WM_SETFOCUS => {
                self.event(Event::Focused);
                None
            }
            WM_DPICHANGED => {
                self.scale = (wparam & 0xffff) as f32 / 96.0 * self.zoom;
                self.engine.invalidate();
                self.dirty = true;
                None
            }
            _ => None,
        }
    }
}

/// The modifier keys held now. Mouse messages also carry shift and ctrl in
/// their flags, which hold for messages sent by other programs too.
fn raw_key(wparam: usize, lparam: isize, down: bool) -> RawKey {
    let virtual_key = wparam as u32;
    let mods = modifiers(0);
    let toggled = |key| unsafe { GetKeyState(key) & 1 != 0 };
    // MAPVK_VK_TO_CHAR: the unshifted character, leaving dead keys alone.
    let character = char::from_u32(unsafe { MapVirtualKeyW(virtual_key, 2) })
        .filter(|c| !c.is_control())
        .map(|c| if mods.shift { c } else { c.to_ascii_lowercase() });
    RawKey {
        virtual_key: virtual_key as u16,
        scan: ((lparam >> 16) & 0xff) as u16,
        extended: lparam & (1 << 24) != 0,
        down,
        mods,
        // VK_CAPITAL, VK_NUMLOCK
        caps_lock: toggled(0x14),
        num_lock: toggled(0x90),
        character,
    }
}

/// The modifier keys held down now, for what a pointer event does not say.
pub fn modifiers_held() -> Modifiers {
    modifiers(0)
}

fn modifiers(mouse_flags: usize) -> Modifiers {
    // VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN
    let held = |key| unsafe { GetKeyState(key) < 0 };
    Modifiers {
        shift: mouse_flags & 0x4 != 0 || held(0x10),
        ctrl: mouse_flags & 0x8 != 0 || held(0x11),
        alt: held(0x12),
        meta: held(0x5B) || held(0x5C),
    }
}

fn show_cursor(cursor: Cursor) {
    // The system's predefined cursor resources.
    let name: Option<u16> = match cursor {
        Cursor::Arrow => Some(32512),
        Cursor::Pointer => Some(32649),
        Cursor::Text => Some(32513),
        Cursor::Crosshair => Some(32515),
        Cursor::Move => Some(32646),
        Cursor::ResizeHorizontal => Some(32644),
        Cursor::ResizeVertical => Some(32645),
        Cursor::NotAllowed => Some(32648),
        Cursor::Hidden => None,
    };
    unsafe {
        SetCursor(name.map_or(null_mut(), |n| LoadCursorW(null_mut(), n as usize as *const u16)));
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    // Answered here: these arrive while the input method is being switched from
    // inside our own handling, when the state is borrowed.
    match msg {
        ime::WM_IME_SETCONTEXT => {
            return DefWindowProcW(hwnd, msg, wparam, ime::without_composition_window(lparam));
        }
        ime::WM_IME_STARTCOMPOSITION => return 0,
        _ => {}
    }
    // Sent when the shell restarts, having forgotten every tray icon.
    if msg >= 0xC000 && msg == RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) {
        let state = GetWindowLongPtrW(hwnd, -21) as *const RefCell<State>;
        if let Some(Ok(state)) = state.as_ref().map(RefCell::try_borrow) {
            if let Some(tray) = &state.tray {
                tray.add();
            }
        }
    }
    // GWLP_USERDATA
    let state = GetWindowLongPtrW(hwnd, -21) as *const RefCell<State>;
    if let Some(cell) = state.as_ref() {
        // A message sent from inside our own handling falls through.
        if let Ok(mut state) = cell.try_borrow_mut() {
            if let Some(result) = state.message(msg, wparam, lparam) {
                return result;
            }
        }
    }
    if msg == WM_DPICHANGED {
        // Adopt the rectangle the system suggests for the new monitor.
        let r = &*(lparam as *const RECT);
        SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, 0x14);
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn create_window(config: &Config, title: &str) -> Result<HWND, String> {
    SetProcessDpiAwarenessContext(-4); // per monitor, v2
    let instance = GetModuleHandleW(null());
    let class_name = wide("LoogWindow");
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: window_proc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: shell::app_icon(),
        hCursor: LoadCursorW(null_mut(), 32512 as *const u16), // arrow
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: shell::app_icon(),
    };
    RegisterClassExW(&class);
    let dpi = GetDpiForSystem();
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: (config.width * dpi / 96) as i32,
        bottom: (config.height * dpi / 96) as i32,
    };
    AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, dpi);
    let title = wide(title);
    let use_default = 0x8000_0000u32 as i32;
    // WS_EX_NOREDIRECTIONBITMAP
    let extended = if config.background == Material::Opaque { 0 } else { 0x0020_0000 };
    // Far off every monitor, and left out of the taskbar (WS_EX_TOOLWINDOW).
    let (extended, at) = if config.background_window {
        (extended | 0x80, -20_000)
    } else {
        (extended, use_default)
    };
    let hwnd = CreateWindowExW(
        extended,
        class_name.as_ptr(),
        title.as_ptr(),
        WS_OVERLAPPEDWINDOW,
        at,
        at,
        rect.right - rect.left,
        rect.bottom - rect.top,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() {
        return Err("CreateWindowExW failed".into());
    }
    if matches!(config.background, Material::Acrylic | Material::Mica) {
        // Older systems ignore these and show the window as merely transparent.
        let set = |attribute: u32, value: u32| {
            DwmSetWindowAttribute(hwnd, attribute, (&value as *const u32).cast(), 4)
        };
        set(20, 1); // dark title bar
        set(38, if config.background == Material::Acrylic { 3 } else { 2 }); // backdrop type
        let whole = MARGINS { left: -1, right: -1, top: -1, bottom: -1 };
        DwmExtendFrameIntoClientArea(hwnd, &whole);
    }
    if config.frameless {
        let dark: u32 = 1;
        DwmSetWindowAttribute(hwnd, 20, (&dark as *const u32).cast(), 4);
    }
    if config.background == Material::Opaque && !config.rounded_corners {
        // DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND; Windows 10 has no
        // such attribute and no rounded corners either.
        let square: u32 = 1;
        DwmSetWindowAttribute(hwnd, 33, (&square as *const u32).cast(), 4);
    }
    Ok(hwnd)
}

pub fn run(app: impl App + 'static, config: Config) -> Result<(), String> {
    run_window(Box::new(app), config, config.title)
}

/// One window and its loop, on this thread, until it is closed and so is every
/// window opened from it.
fn run_window(app: Box<dyn App>, config: Config, title: &str) -> Result<(), String> {
    let mut others = Vec::new();
    unsafe {
        let hwnd = create_window(&config, title)?;
        let remembered = config.remember.and_then(placement::load);
        if let Some(p) = remembered {
            // Not where a monitor no longer is; tests stay off all of them.
            if config.background_window || placement::on_a_monitor(p) {
                // SWP_NOZORDER | SWP_NOACTIVATE
                SetWindowPos(hwnd, null_mut(), p.x, p.y, p.width, p.height, 0x14);
            }
        }
        let transparent = config.background != Material::Opaque;
        let display = Display::open(config.gpu, hwnd, transparent, true)?;
        let state = Box::new(RefCell::new(State {
            app,
            engine: Engine::new(true),
            display: Some(display),
            rebuilt: None,
            retired: None,
            above: true,
            frame_gap: frame_gap(config.max_fps, false),
            max_fps: config.max_fps,
            due: None,
            raster: GdiRasterizer::new(FONT),
            preference: config.gpu,
            hwnd,
            scale: GetDpiForWindow(hwnd) as f32 / 96.0,
            zoom: 1.0,
            start: Instant::now(),
            minimized: false,
            dirty: true,
            ready: false,
            presented_since_trim: false,
            drawn_at: Instant::now(),
            tracking_mouse: false,
            transparent,
            cursor: Cursor::Arrow,
            clicks: Clicks::default(),
            held: 0,
            pointer: (0.0, 0.0),
            high_surrogate: 0,
            text_input: None,
            woken: Arc::default(),
            accessible: false,
            pending: Vec::new(),
            menu_wanted: false,
            tray: None,
            notice: None,
            config,
            place: remembered,
            covered: (false, None),
        }));
        state.borrow_mut().follow_system();
        SetWindowLongPtrW(hwnd, -21, &*state as *const RefCell<State> as isize);
        // Off until a draw asks for text: an application without any never
        // loads an input method.
        ime::enable(hwnd, false);
        let waker = {
            let pending = state.borrow().woken.clone();
            let window = hwnd as usize;
            Waker::new(move || {
                // One message however many calls; a failed post can be retried.
                if !pending.swap(true, Ordering::AcqRel)
                    && PostMessageW(window as HWND, WM_WAKE, 0, 0) == 0
                {
                    pending.store(false, Ordering::Release);
                }
            })
        };
        state.borrow_mut().app.start(waker);
        if config.frameless {
            // Asked again now that there is state to answer with:
            // SWP_FRAMECHANGED, keeping place, size and order.
            SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, 0x37);
        }
        // SW_SHOWNOACTIVATE for a window that must not take the focus.
        // SW_SHOWMAXIMIZED, if that is how it was left.
        let maximized = remembered.is_some_and(|p| p.maximized) && !config.background_window;
        let show = match (config.background_window, maximized) {
            (true, _) => 4,
            (false, true) => 3,
            _ => 5,
        };
        ShowWindow(hwnd, show);
        state.borrow_mut().note_place();
        if maximized {
            state.borrow_mut().note_place();
        }
        shell::accept_drops(hwnd);
        run_loop(&state, &mut others);
        {
            let s = state.borrow();
            if let (Some(name), Some(place)) = (config.remember, s.place) {
                placement::save(name, place);
            }
            if s.accessible {
                uia::forget(hwnd);
            }
        }
        SetWindowLongPtrW(hwnd, -21, 0);
        // The icons go with the state, while the window still exists.
        drop(state);
        DestroyWindow(hwnd);
    }
    for other in others {
        let _ = other.join();
    }
    Ok(())
}

/// Does one thing the application asked of the desktop. Nothing is borrowed
/// while a dialog is up, so the window goes on drawing behind it.
fn perform(state: &RefCell<State>, request: Request, others: &mut Vec<std::thread::JoinHandle<()>>) {
    let (hwnd, config) = {
        let s = state.borrow();
        (s.hwnd, s.config)
    };
    match request {
        Request::OpenFile { tag, multiple, filters } => {
            let files = dialogs::open(hwnd, multiple, &filters);
            let mut s = state.borrow_mut();
            s.dirty |= s.app.files(tag, files);
        }
        Request::SaveFile { tag, suggested, filters, bytes } => {
            let name = dialogs::save(hwnd, &suggested, &filters, &bytes);
            let mut s = state.borrow_mut();
            s.dirty |= s.app.saved(tag, name);
        }
        Request::PickPaths { tag, folder, multiple, filters } => {
            let paths = dialogs::pick(hwnd, folder, multiple, &filters);
            let mut s = state.borrow_mut();
            s.dirty |= s.app.paths(tag, paths);
        }
        Request::PickSave { tag, suggested, filters } => {
            let path = dialogs::pick_save(hwnd, &suggested, &filters);
            let mut s = state.borrow_mut();
            s.dirty |= s.app.paths(tag, path.into_iter().collect());
        }
        // SW_MINIMIZE
        Request::Minimize => unsafe {
            ShowWindow(hwnd, 6);
        },
        Request::Zoom(zoom) => {
            let mut s = state.borrow_mut();
            let zoom = zoom.clamp(0.5, 3.0);
            if zoom != s.zoom {
                s.scale = s.scale / s.zoom * zoom;
                s.zoom = zoom;
                s.engine.invalidate();
                s.dirty = true;
            }
        }
        Request::Announce(text) => {
            let heard = state.borrow().accessible;
            if heard {
                uia::announce(hwnd, &text);
            }
        }
        // SW_RESTORE or SW_MAXIMIZE
        Request::ToggleMaximize => unsafe {
            ShowWindow(hwnd, if IsZoomed(hwnd) != 0 { 9 } else { 3 });
        },
        Request::Close => unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        },
        Request::Paste => {
            state.borrow_mut().paste();
        }
        Request::ReadClipboard => {
            let mut state = state.borrow_mut();
            let text = clipboard::get(hwnd).unwrap_or_default();
            let changed = state.app.clipboard_read(&text);
            state.dirty |= changed;
        }
        Request::Title(title) => unsafe {
            SetWindowTextW(hwnd, wide(&title).as_ptr());
        },
        Request::OpenLink(address) => {
            if !shell::open_link(hwnd, &address) {
                eprintln!("render: could not open {address}");
            }
        }
        Request::Notify { title, body } => {
            let s = &mut *state.borrow_mut();
            // Through the tray icon there is, or one put there for the purpose.
            if s.tray.is_none() && s.notice.is_none() {
                let tray = crate::desktop::Tray { tooltip: config.title.to_string(), items: Vec::new() };
                s.notice = TrayIcon::show(hwnd, 2, tray);
            }
            let shown = s.tray.as_ref().or(s.notice.as_ref()).is_some_and(|icon| icon.notify(&title, &body));
            if !shown {
                eprintln!("render: the notification was refused");
            }
        }
        Request::Tray(tray) => {
            let mut s = state.borrow_mut();
            // The old one first: they share an id.
            s.tray = None;
            s.tray = tray.and_then(|tray| TrayIcon::show(hwnd, 1, tray));
        }
        Request::OpenWindow(NewWindow { title, width, height, app }) => {
            let config = Config { width, height, remember: None, ..config };
            // Its own thread, message queue and device.
            others.push(std::thread::spawn(move || {
                if let Err(message) = run_window(app(), config, &title) {
                    eprintln!("render: cannot open the window: {message}");
                }
            }));
        }
    }
}

/// A timer that is precise without raising the system-wide clock rate, which
/// would cost power in every process. Null before Windows 10 1803.
unsafe fn precise_timer() -> HANDLE {
    // CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS
    CreateWaitableTimerExW(null(), null(), 0x2, 0x001F_0003)
}

/// A repeating deadline that does not drift unless it falls behind.
#[derive(Default)]
struct Schedule {
    due: Option<Instant>,
    previous: Option<Instant>,
}

impl Schedule {
    /// Returns `true` when the deadline has passed.
    fn poll(&mut self, delay: Option<Duration>) -> bool {
        let Some(delay) = delay else {
            *self = Schedule::default();
            return false;
        };
        let now = Instant::now();
        let previous = self.previous;
        let due = *self.due.get_or_insert_with(|| {
            previous.map(|t| t + delay).filter(|&t| t > now).unwrap_or(now + delay)
        });
        if now < due {
            return false;
        }
        self.previous = self.due.take();
        true
    }
}

/// The wait, in milliseconds and as an instant, until the first of these.
fn first_of(deadlines: &[Option<Instant>]) -> Option<(u32, Option<Instant>)> {
    let at = deadlines.iter().flatten().min().copied()?;
    let left = at.saturating_duration_since(Instant::now());
    Some(((left + Duration::from_micros(999)).as_millis() as u32, Some(at)))
}

unsafe fn run_loop(state: &RefCell<State>, others: &mut Vec<std::thread::JoinHandle<()>>) {
    let timer = precise_timer();
    let (mut ticks, mut redraws) = (Schedule::default(), Schedule::default());
    let mut msg: MSG = std::mem::zeroed();
    loop {
        // No borrow is held here, so the window procedure can take one.
        while PeekMessageW(&mut msg, null_mut(), 0, 0, 1) != 0 {
            if msg.message == WM_QUIT {
                if !timer.is_null() {
                    CloseHandle(timer);
                }
                return;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let (pending, menu) = {
            let s = &mut *state.borrow_mut();
            let menu = std::mem::take(&mut s.menu_wanted)
                .then(|| s.tray.as_ref().map(|t| (s.hwnd, t.tray.items.clone())))
                .flatten();
            (std::mem::take(&mut s.pending), menu)
        };
        if let Some((hwnd, items)) = menu {
            let chosen = shell::show_menu(hwnd, &items);
            if chosen != 0 {
                let mut s = state.borrow_mut();
                s.dirty |= s.app.menu(chosen);
            }
            continue;
        }
        if !pending.is_empty() {
            pending.into_iter().for_each(|request| perform(state, request, others));
            continue;
        }

        let (timeout, deadline) = {
            let s = &mut *state.borrow_mut();
            let (wake, redraw) = if s.minimized {
                (Wake::Idle, None)
            } else {
                (s.app.wake(), s.engine.redraw_after())
            };
            let every_frame = wake == Wake::NextFrame || redraw == Some(Duration::ZERO);
            let tick = match wake {
                Wake::After(delay) => Some(delay),
                _ => None,
            };
            if ticks.poll(tick) {
                s.event(Event::Tick);
            }
            if redraws.poll(redraw.filter(|d| !d.is_zero())) {
                s.dirty = true;
            }

            // Nobody can see an animation behind other windows: look again
            // later instead of drawing it.
            let animating = every_frame || !redraws.due.is_none() || redraw.is_some();
            if animating && !s.minimized && s.covered() {
                first_of(&[ticks.due, Some(Instant::now() + LOOK_EVERY)]).unwrap_or((INFINITE, None))
            } else if (s.dirty || every_frame) && !s.minimized {
                // Too soon after the last frame: wait for the beat. Input is
                // still handled as it arrives, and lands in that frame.
                match first_of(&[s.due.filter(|&due| Instant::now() < due)]) {
                    Some(wait) => first_of(&[wait.1, ticks.due, redraws.due]).unwrap_or(wait),
                    None => {
                        // A present also waits for the display. Without one,
                        // sleep a frame rather than spin.
                        if s.render() || !every_frame {
                            continue;
                        }
                        (16, None)
                    }
                }
            } else {
                let trim = s.presented_since_trim.then(|| s.drawn_at + TRIM_AFTER);
                if trim.is_some_and(|at| Instant::now() >= at) {
                    s.trim();
                    continue;
                }
                first_of(&[ticks.due, redraws.due, trim]).unwrap_or((INFINITE, None))
            }
        };

        // With a deadline pending, wait on the precise timer instead of the
        // millisecond timeout.
        let mut handles = 0;
        if let Some(at) = deadline.filter(|_| !timer.is_null() && timeout != 0) {
            let left = at.saturating_duration_since(Instant::now());
            let due = -((left.as_nanos() / 100).max(1) as i64);
            if SetWaitableTimer(timer, &due, 0, null(), null(), 0) != 0 {
                handles = 1;
            }
        }
        let limit = if handles == 1 { INFINITE } else { timeout };
        // QS_ALLINPUT, MWMO_INPUTAVAILABLE
        MsgWaitForMultipleObjectsEx(handles, &timer, limit, 0x04FF, 0x0004);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_e03_frames_come_half_as_often_on_battery() {
        let ms = |fps, saving| frame_gap(fps, saving).as_secs_f64() * 1000.0;
        assert!((ms(60, false) - 16.67).abs() < 0.1);
        assert!((ms(60, true) - 33.33).abs() < 0.1);
        assert_eq!(ms(0, false), 0.0, "uncapped follows the display");
        assert!((ms(0, true) - 33.33).abs() < 0.1, "but not on battery");
    }
}
