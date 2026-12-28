//! Real windows, off every screen, asked for what a desktop gives and sent
//! what a desktop sends.

use loog_render::desktop::{File, Filter, NewWindow, Request};
use loog_render::platform::win32::{run, Config, GpuPreference, Material};
use loog_render::{App, Canvas, Color, Event, FrameInfo, Rect, Waker};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::thread::{sleep, JoinHandle};
use std::time::{Duration, Instant};

type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct CreateStruct {
    parameters: Handle,
    instance: Handle,
    menu: Handle,
    parent: Handle,
    height: i32,
    width: i32,
    y: i32,
    x: i32,
    style: i32,
}

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(each: unsafe extern "system" fn(Handle, isize) -> i32, data: isize) -> i32;
    fn EnumChildWindows(parent: Handle, each: unsafe extern "system" fn(Handle, isize) -> i32, data: isize) -> i32;
    fn GetWindowTextW(hwnd: Handle, out: *mut u16, max: i32) -> i32;
    fn GetClassNameW(hwnd: Handle, out: *mut u16, max: i32) -> i32;
    fn GetWindowThreadProcessId(hwnd: Handle, process: *mut u32) -> u32;
    fn GetWindow(hwnd: Handle, command: u32) -> Handle;
    fn IsWindow(hwnd: Handle) -> i32;
    fn IsWindowVisible(hwnd: Handle) -> i32;
    fn GetWindowRect(hwnd: Handle, out: *mut Area) -> i32;
    fn GetClientRect(hwnd: Handle, out: *mut Area) -> i32;
    fn SetWindowPos(hwnd: Handle, after: Handle, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn ShowWindow(hwnd: Handle, command: i32) -> i32;
    fn PostMessageW(hwnd: Handle, message: u32, wparam: usize, lparam: isize) -> i32;
    fn SendMessageW(hwnd: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn PeekMessageW(message: *mut [u64; 6], hwnd: Handle, first: u32, last: u32, remove: u32) -> i32;
    fn DispatchMessageW(message: *const [u64; 6]) -> isize;
    fn CreateWindowExW(
        extended: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32,
        parent: Handle, menu: Handle, instance: Handle, parameter: *const c_void,
    ) -> Handle;
    fn DestroyWindow(hwnd: Handle) -> i32;
    fn SetWindowsHookExW(kind: i32, hook: unsafe extern "system" fn(i32, usize, isize) -> isize, module: Handle, thread: u32) -> Handle;
    fn CallNextHookEx(hook: Handle, code: i32, wparam: usize, lparam: isize) -> isize;
    fn SetWindowLongPtrW(hwnd: Handle, index: i32, value: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: Handle, index: i32) -> isize;
    fn SetLayeredWindowAttributes(hwnd: Handle, key: u32, alpha: u8, flags: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> Handle;
    fn GetThreadTimes(thread: Handle, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
    fn GlobalLock(block: Handle) -> *mut u8;
    fn GlobalUnlock(block: Handle) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[derive(Default)]
struct Log {
    waker: Option<Waker>,
    thread: u32,
    draws: u32,
    size: (f32, f32),
    wanted: Vec<Request>,
    animate: bool,
    files: Vec<(u32, Vec<File>)>,
    saved: Vec<(u32, Option<String>)>,
    dropped: Vec<(f32, f32, Vec<File>)>,
    menu: Vec<u32>,
}

/// An application that does what the test says and notes what it is told.
struct Probe {
    log: Arc<Mutex<Log>>,
    /// Runs on the window's thread before its first frame.
    before: fn(),
}

impl App for Probe {
    fn start(&mut self, waker: Waker) {
        let mut log = self.log.lock().unwrap();
        log.waker = Some(waker);
        log.thread = unsafe { GetCurrentThreadId() };
        drop(log);
        (self.before)();
    }
    fn event(&mut self, event: Event) -> bool {
        matches!(event, Event::Woken)
    }
    fn draw(&mut self, c: &mut Canvas<'_>, info: &FrameInfo<'_>) {
        let mut log = self.log.lock().unwrap();
        log.draws += 1;
        log.size = (info.width, info.height);
        std::mem::take(&mut log.wanted).into_iter().for_each(|r| c.request(r));
        // Something that moves, so that every frame of an animation differs.
        let x = if log.animate { (log.draws % 100) as f32 } else { 0.0 };
        c.fill(Rect::new(x, 0.0, 10.0, 10.0), Color::rgb(0xffffff));
        if log.animate {
            c.animate();
        }
    }
    fn files(&mut self, tag: u32, files: Vec<File>) -> bool {
        self.log.lock().unwrap().files.push((tag, files));
        true
    }
    fn saved(&mut self, tag: u32, name: Option<String>) -> bool {
        self.log.lock().unwrap().saved.push((tag, name));
        true
    }
    fn dropped(&mut self, x: f32, y: f32, files: Vec<File>) -> bool {
        self.log.lock().unwrap().dropped.push((x, y, files));
        true
    }
    fn menu(&mut self, id: u32) -> bool {
        self.log.lock().unwrap().menu.push(id);
        true
    }
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(found) = f() {
            return found;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "timed out: {what}");
        sleep(Duration::from_millis(20));
    }
}

/// Every window of this process, with its class and title.
fn windows() -> Vec<(usize, String, String)> {
    unsafe extern "system" fn each(hwnd: Handle, data: isize) -> i32 {
        let all = &mut *(data as *mut Vec<(usize, String, String)>);
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, &mut process);
        if process == std::process::id() {
            let text = |get: unsafe extern "system" fn(Handle, *mut u16, i32) -> i32| {
                let mut out = [0u16; 128];
                let n = get(hwnd, out.as_mut_ptr(), 128);
                String::from_utf16_lossy(&out[..n.max(0) as usize])
            };
            all.push((hwnd as usize, text(GetClassNameW), text(GetWindowTextW)));
        }
        1
    }
    let mut all: Vec<(usize, String, String)> = Vec::new();
    unsafe { EnumWindows(each, &mut all as *mut _ as isize) };
    all
}

fn window_titled(title: &str) -> Handle {
    until(title, || {
        let found = windows().into_iter().find(|w| w.1 == "EmberWindow" && w.2 == title)?;
        (unsafe { IsWindowVisible(found.0 as Handle) } != 0).then_some(found.0 as Handle)
    })
}

struct Opened {
    hwnd: Handle,
    log: Arc<Mutex<Log>>,
    thread: Option<JoinHandle<Result<(), String>>>,
}

fn open(title: &'static str, remember: Option<&'static str>, before: fn()) -> Opened {
    let log = Arc::new(Mutex::new(Log::default()));
    let probe = Probe { log: log.clone(), before };
    let thread = std::thread::spawn(move || {
        let config = Config {
            title,
            width: 500,
            height: 400,
            gpu: GpuPreference::LowPower,
            background: Material::Opaque,
            max_fps: 60,
            rounded_corners: false,
            background_window: true,
            remember,
            frameless: false,
        };
        run(probe, config)
    });
    let hwnd = window_titled(title);
    until("the first frame", || (log.lock().unwrap().draws > 0).then_some(()));
    Opened { hwnd, log, thread: Some(thread) }
}

impl Opened {
    fn ask(&self, request: Request) {
        let mut log = self.log.lock().unwrap();
        log.wanted.push(request);
        log.waker.as_ref().expect("started").wake();
    }

    fn draws(&self) -> u32 {
        self.log.lock().unwrap().draws
    }

    fn rect(&self) -> Area {
        let mut r = Area::default();
        unsafe { GetWindowRect(self.hwnd, &mut r) };
        r
    }

    fn move_to(&self, x: i32, y: i32, w: i32, h: i32) {
        // SWP_NOZORDER | SWP_NOACTIVATE
        unsafe { SetWindowPos(self.hwnd, null_mut(), x, y, w, h, 0x14) };
    }

    fn close(mut self) {
        unsafe { PostMessageW(self.hwnd, 0x0010, 0, 0) };
        self.thread.take().expect("running").join().expect("no panic").expect("ran");
    }
}

fn nothing() {}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_d02_dropped_files_arrive_with_their_contents() {
    let w = open("loog-test-drop", None, nothing);
    let path = std::env::temp_dir().join(format!("loog-drop-{}.txt", std::process::id()));
    std::fs::write(&path, "拖进来的内容").expect("a file");
    // DROPFILES: offset of the names, the point, two flags, then the names.
    let names: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let header: [i32; 5] = [20, 120, 80, 0, 1];
    unsafe {
        // GMEM_MOVEABLE | GMEM_ZEROINIT
        let block = GlobalAlloc(0x42, 20 + names.len() * 2);
        let to = GlobalLock(block);
        std::ptr::copy_nonoverlapping(header.as_ptr().cast::<u8>(), to, 20);
        std::ptr::copy_nonoverlapping(names.as_ptr().cast::<u8>(), to.add(20), names.len() * 2);
        GlobalUnlock(block);
        assert_ne!(PostMessageW(w.hwnd, 0x0233, block as usize, 0), 0);
    }
    let (x, y, files) = until("the drop", || w.log.lock().unwrap().dropped.pop());
    let mut client = Area::default();
    unsafe { GetClientRect(w.hwnd, &mut client) };
    let scale = client.right as f32 / w.log.lock().unwrap().size.0;
    assert!((x * scale - 120.0).abs() < 1.0 && (y * scale - 80.0).abs() < 1.0, "{x} {y} at {scale}");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, path.file_name().unwrap().to_string_lossy());
    assert_eq!(files[0].bytes, "拖进来的内容".as_bytes());
    let _ = std::fs::remove_file(path);
    w.close();
}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_d03_a_second_window_lives_its_own_life() {
    let w = open("loog-test-first", None, nothing);
    let log = Arc::new(Mutex::new(Log::default()));
    let second = log.clone();
    w.ask(Request::OpenWindow(NewWindow {
        title: "loog-test-second".into(),
        width: 300,
        height: 200,
        app: Box::new(move || Box::new(Probe { log: second, before: nothing })),
    }));
    let other = window_titled("loog-test-second");
    until("its first frame", || (log.lock().unwrap().draws > 0).then_some(()));
    assert_ne!(log.lock().unwrap().thread, w.log.lock().unwrap().thread);
    assert!(log.lock().unwrap().size.0 < w.log.lock().unwrap().size.0);
    // Closing the first leaves the second working.
    unsafe { PostMessageW(w.hwnd, 0x0010, 0, 0) };
    until("the first to go", || (unsafe { IsWindow(w.hwnd) } == 0).then_some(()));
    let before = log.lock().unwrap().draws;
    log.lock().unwrap().animate = true;
    log.lock().unwrap().waker.as_ref().expect("started").wake();
    until("the second to draw", || (log.lock().unwrap().draws > before).then_some(()));
    log.lock().unwrap().animate = false;
    let mut w = w;
    assert!(!w.thread.as_ref().expect("running").is_finished(), "the program waits for it");
    unsafe { PostMessageW(other, 0x0010, 0, 0) };
    w.thread.take().expect("running").join().expect("no panic").expect("ran");
}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_d04_a_tray_menu_choice_reaches_the_application() {
    let w = open("loog-test-tray", None, nothing);
    let items = vec![loog_render::desktop::MenuItem { id: 7, label: "动作".into(), checked: false }];
    w.ask(Request::Tray(Some(loog_render::desktop::Tray { tooltip: "Loog 测试".into(), items })));
    sleep(Duration::from_millis(200));
    // What the menu sends when an item is picked.
    unsafe { PostMessageW(w.hwnd, 0x0111, 7, 0) };
    assert_eq!(until("the choice", || w.log.lock().unwrap().menu.pop()), 7);
    w.ask(Request::Tray(None));
    w.close();
}

/// Keeps dialogs out of sight and from taking the focus, while testing them.
unsafe extern "system" fn hide_dialogs(code: i32, wparam: usize, lparam: isize) -> isize {
    let hwnd = wparam as Handle;
    // HCBT_CREATEWND: place top level windows off every monitor.
    if code == 3 {
        let info = *(lparam as *const *mut CreateStruct);
        if (*info).style as u32 & 0x4000_0000 == 0 {
            ((*info).x, (*info).y) = (-24_000, -24_000);
        }
    }
    // HCBT_ACTIVATE: make it see-through, and refuse the activation.
    if code == 5 {
        let mut class = [0u16; 16];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), 16);
        if String::from_utf16_lossy(&class[..n as usize]) == "#32770" {
            SetWindowLongPtrW(hwnd, -20, GetWindowLongPtrW(hwnd, -20) | 0x0008_0000);
            SetLayeredWindowAttributes(hwnd, 0, 0, 2);
            SetWindowPos(hwnd, null_mut(), -24_000, -24_000, 0, 0, 0x15);
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

fn hook() {
    // WH_CBT
    unsafe { SetWindowsHookExW(5, hide_dialogs, null_mut(), GetCurrentThreadId()) };
}

/// The dialog a window has up, with the box the file name is typed in.
fn dialog_of(owner: Handle) -> (Handle, Handle) {
    unsafe extern "system" fn edit(hwnd: Handle, data: isize) -> i32 {
        let mut class = [0u16; 16];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), 16);
        // The name box sits in a combo box; the address bar is something else.
        if String::from_utf16_lossy(&class[..n as usize]) == "Edit" {
            *(data as *mut usize) = hwnd as usize;
            return 0;
        }
        1
    }
    until("a dialog", || {
        let dialog = windows()
            .into_iter()
            .find(|w| w.1 == "#32770" && unsafe { GetWindow(w.0 as Handle, 4) } == owner)?
            .0 as Handle;
        let mut found = 0usize;
        unsafe { EnumChildWindows(dialog, edit, &mut found as *mut usize as isize) };
        (found != 0).then_some((dialog, found as Handle))
    })
}

/// Types a path into the dialog and presses its default button.
fn answer(owner: Handle, path: &std::path::Path) {
    let (dialog, edit) = dialog_of(owner);
    sleep(Duration::from_millis(500));
    let text = wide(&path.to_string_lossy());
    unsafe {
        SendMessageW(edit, 0x000C, 0, text.as_ptr() as isize);
        PostMessageW(dialog, 0x0111, 1, 0);
    }
}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_d01_open_and_save_dialogs_give_and_take_files() {
    let w = open("loog-test-dialog", None, hook);
    let dir = std::env::temp_dir();
    let path = dir.join(format!("loog-open-dialog-{}.txt", std::process::id()));
    std::fs::write(&path, "对话框读到的内容").expect("a file");
    let text = || vec![Filter { name: "文本".into(), extensions: vec!["txt".into()] }];

    w.ask(Request::OpenFile { tag: 1, multiple: false, filters: text() });
    answer(w.hwnd, &path);
    let (tag, files) = until("the file", || w.log.lock().unwrap().files.pop());
    assert_eq!((tag, files.len()), (1, 1));
    assert_eq!(files[0].bytes, "对话框读到的内容".as_bytes());

    // Cancelled: an answer with nothing in it.
    w.ask(Request::OpenFile { tag: 2, multiple: true, filters: text() });
    let (dialog, _) = dialog_of(w.hwnd);
    sleep(Duration::from_millis(500));
    unsafe { PostMessageW(dialog, 0x0111, 2, 0) };
    assert_eq!(until("the cancel", || w.log.lock().unwrap().files.pop()), (2, Vec::new()));

    let out = dir.join(format!("loog-save-dialog-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&out);
    w.ask(Request::SaveFile { tag: 3, suggested: "建议.txt".into(), filters: text(), bytes: "保存的内容".into() });
    answer(w.hwnd, &out);
    let (tag, name) = until("the save", || w.log.lock().unwrap().saved.pop());
    assert_eq!((tag, name), (3, Some(out.file_name().unwrap().to_string_lossy().into_owned())));
    assert_eq!(std::fs::read(&out).expect("written"), "保存的内容".as_bytes());
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(out);
    w.close();
}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_d07_moving_to_a_denser_monitor_rescales() {
    let w = open("loog-test-dpi", None, nothing);
    let scale = |w: &Opened| {
        let mut client = Area::default();
        unsafe { GetClientRect(w.hwnd, &mut client) };
        client.right as f32 / w.log.lock().unwrap().size.0
    };
    let was = scale(&w);
    let dpi = (was * 96.0).round() as usize;
    let next = if dpi == 192 { 144 } else { 192 };
    // What the system sends, with the place it suggests on the new monitor.
    let suggested = Area { left: -21_000, top: -21_000, right: -20_000, bottom: -20_200 };
    unsafe { SendMessageW(w.hwnd, 0x02E0, next | next << 16, &suggested as *const Area as isize) };
    until("the new scale", || ((scale(&w) - next as f32 / 96.0).abs() < 0.01).then_some(()));
    assert_eq!(w.rect(), suggested, "the suggested place is taken");
    w.close();
}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_d09_the_window_comes_back_where_it_was() {
    let name: &'static str = Box::leak(format!("test-window-{}", std::process::id()).into_boxed_str());
    let w = open("loog-test-place", Some(name), nothing);
    w.move_to(-23_000, -22_500, 640, 480);
    let left_at = w.rect();
    sleep(Duration::from_millis(100));
    w.close();
    let again = open("loog-test-place", Some(name), nothing);
    assert_eq!(again.rect(), left_at);
    again.close();
    let key = format!(r"HKCU\Software\Loog\{name}");
    let gone = std::process::Command::new("reg").args(["delete", &key, "/f"]).output().expect("reg");
    assert!(gone.status.success(), "it was kept in the registry");
}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_d08_the_program_and_its_window_carry_the_icon() {
    #[link(name = "shell32")]
    extern "system" {
        fn ExtractIconExW(file: *const u16, index: i32, large: *mut Handle, small: *mut Handle, count: u32) -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: Handle) -> Handle;
        fn ReleaseDC(hwnd: Handle, dc: Handle) -> i32;
        fn DrawIconEx(dc: Handle, x: i32, y: i32, icon: Handle, w: i32, h: i32, step: u32, brush: Handle, flags: u32) -> i32;
        fn GetClassLongPtrW(hwnd: Handle, index: i32) -> usize;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(dc: Handle) -> Handle;
        fn CreateCompatibleBitmap(dc: Handle, width: i32, height: i32) -> Handle;
        fn SelectObject(dc: Handle, object: Handle) -> Handle;
        fn GetPixel(dc: Handle, x: i32, y: i32) -> u32;
        fn DeleteObject(object: Handle) -> i32;
        fn DeleteDC(dc: Handle) -> i32;
    }
    let program = std::env::current_exe().expect("this program");
    let path = wide(&program.to_string_lossy());
    // -1 asks how many icons the file has.
    assert_eq!(unsafe { ExtractIconExW(path.as_ptr(), -1, null_mut(), null_mut(), 0) }, 1);
    let w = open("loog-test-icon", None, nothing);
    // What the window shows, drawn and looked at: the heart of the flame.
    let colour = unsafe {
        // GCLP_HICON
        let icon = GetClassLongPtrW(w.hwnd, -14) as Handle;
        let dc = CreateCompatibleDC(null_mut());
        let screen = GetDC(null_mut());
        let bitmap = CreateCompatibleBitmap(screen, 32, 32);
        ReleaseDC(null_mut(), screen);
        let was = SelectObject(dc, bitmap);
        // DI_NORMAL
        assert_ne!(DrawIconEx(dc, 0, 0, icon, 32, 32, 0, null_mut(), 3), 0);
        let colour = GetPixel(dc, 16, 22);
        SelectObject(dc, was);
        DeleteObject(bitmap);
        DeleteDC(dc);
        colour
    };
    // Blue, green, red: yellow 0xfde047.
    assert_eq!(colour, 0x0047_e0fd);
    w.close();
}

/// Processor time a thread has used, in units of 100 ns.
fn busy(thread: u32) -> u64 {
    unsafe {
        // THREAD_QUERY_LIMITED_INFORMATION
        let handle = OpenThread(0x0800, 0, thread);
        let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
        assert_ne!(GetThreadTimes(handle, &mut created, &mut exited, &mut kernel, &mut user), 0);
        CloseHandle(handle);
        kernel + user
    }
}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_e01_a_still_window_draws_nothing_and_uses_no_processor() {
    let w = open("loog-test-idle", None, nothing);
    w.move_to(-26_000, -26_000, 500, 400);
    // Past the trim that follows the last frame.
    sleep(Duration::from_secs(4));
    let thread = w.log.lock().unwrap().thread;
    let (draws, time) = (w.draws(), busy(thread));
    sleep(Duration::from_secs(5));
    assert_eq!(w.draws(), draws, "frames while nothing happens");
    assert_eq!(busy(thread), time, "processor time while nothing happens");
    w.close();
}

#[test]
#[ignore = "opens windows on the desktop"]
fn goal_e02_nothing_is_drawn_while_it_cannot_be_seen() {
    let w = open("loog-test-hidden", None, nothing);
    w.move_to(-28_000, -28_000, 500, 400);
    w.log.lock().unwrap().animate = true;
    w.log.lock().unwrap().waker.as_ref().expect("started").wake();
    let pump = |time: u64| {
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(time) {
            let mut message = [0u64; 6];
            while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, 1) } != 0 {
                unsafe { DispatchMessageW(&message) };
            }
            sleep(Duration::from_millis(10));
        }
    };
    let drawn = |time: u64| {
        let before = w.draws();
        pump(time);
        w.draws() - before
    };
    assert!(drawn(1000) > 20, "it animates");

    // Another window over the whole of it.
    let class = wide("STATIC");
    let cover = unsafe {
        // WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE; WS_POPUP
        CreateWindowExW(
            0x0800_0088, class.as_ptr(), null(), 0x8000_0000, -28_100, -28_100, 900, 800,
            null_mut(), null_mut(), null_mut(), null(),
        )
    };
    unsafe { ShowWindow(cover, 4) };
    pump(900);
    assert_eq!(drawn(1500), 0, "covered");
    unsafe { DestroyWindow(cover) };
    pump(900);
    assert!(drawn(1000) > 20, "uncovered again");

    // SW_SHOWMINNOACTIVE, then SW_SHOWNOACTIVATE.
    unsafe { ShowWindow(w.hwnd, 7) };
    pump(500);
    assert_eq!(drawn(1500), 0, "minimized");
    unsafe { ShowWindow(w.hwnd, 4) };
    pump(900);
    assert!(drawn(1000) > 20, "restored");
    w.log.lock().unwrap().animate = false;
    w.close();
}
