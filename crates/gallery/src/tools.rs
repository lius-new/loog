//! Checks and screenshots of the workbench, without a window.

use loog_render::platform::win32::{GpuPreference, Offscreen};
use loog_render::{App, Event, Key};
use loog_gallery::{pages, Workbench, SIDEBAR};

const WIDTH: u32 = 1100;
const HEIGHT: u32 = 720;

fn step(screen: &mut Offscreen, app: &mut Workbench, time: &mut f64) -> Result<usize, String> {
    *time += 0.11;
    screen.frame(app, *time)?;
    Ok(usize::from(screen.verify()? != 0))
}

/// Uses every page with the pointer and the keyboard, comparing each partial
/// redraw with a full one.
pub fn selftest(gpu: GpuPreference) -> Result<(), String> {
    let mut screen = Offscreen::new(WIDTH, HEIGHT, 1.0, gpu)?;
    let mut failures = 0;
    for (number, page) in pages::ALL.iter().enumerate() {
        let mut app = Workbench::open(number + 1);
        let mut time = number as f64 * 100.0;
        let mut wrong = step(&mut screen, &mut app, &mut time)? + step(&mut screen, &mut app, &mut time)?;
        let targets: Vec<(f32, f32)> = app
            .ui
            .nodes()
            .iter()
            .filter(|n| n.rect.x > SIDEBAR && n.rect.y > 60.0 && !n.disabled)
            .map(|n| n.rect.center())
            .take(24)
            .collect();
        for (x, y) in targets {
            for event in [Event::PointerMove { x, y }, Event::press(x, y), Event::release(x, y), Event::key(Key::Escape)] {
                app.event(event);
                wrong += step(&mut screen, &mut app, &mut time)?;
            }
        }
        for key in [Key::Tab, Key::Tab, Key::Tab, Key::Space, Key::Down, Key::Right, Key::Enter, Key::Escape] {
            app.event(Event::key(key));
            wrong += step(&mut screen, &mut app, &mut time)?;
        }
        println!("page {:02} {:<18} mismatched frames {wrong}", number + 1, page.name);
        failures += wrong;
    }
    if failures == 0 {
        println!("PASS");
        Ok(())
    } else {
        println!("FAIL");
        Err(format!("{failures} frames differ"))
    }
}

pub fn screenshot(mut app: Workbench, path: &str, args: &[String], gpu: GpuPreference) -> Result<(), String> {
    let mut screen = Offscreen::new(WIDTH, HEIGHT, 1.0, gpu)?;
    let mut time = 1.0;
    screen.frame(&mut app, time)?;
    screen.frame(&mut app, time)?;
    // Whatever moves on arriving has arrived by the time of the picture.
    time += 1.0;
    screen.frame(&mut app, time)?;
    for pair in args.windows(2) {
        let Some((x, y)) = pair[1].split_once(',') else { continue };
        let (Ok(x), Ok(y)) = (x.parse(), y.parse()) else { continue };
        if pair[0] == "--click" {
            for event in [Event::PointerMove { x, y }, Event::press(x, y), Event::release(x, y)] {
                app.event(event);
                time += 0.2;
                screen.frame(&mut app, time)?;
            }
            time += 1.0;
            screen.frame(&mut app, time)?;
            screen.frame(&mut app, time + 0.1)?;
        }
    }
    // The moment to take the picture at, for what never comes to rest.
    if let Some(at) = args.windows(2).find(|p| p[0] == "--at").and_then(|p| p[1].parse().ok()) {
        screen.frame(&mut app, at)?;
    }
    let png = png(&screen.pixels()?, WIDTH, HEIGHT);
    std::fs::write(path, png).map_err(|e| e.to_string())
}

/// An uncompressed PNG from BGRA pixels, to avoid an image dependency.
fn png(bgra: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity(bgra.len() + height as usize);
    for row in bgra.chunks(width as usize * 4) {
        raw.push(0); // no filter
        for p in row.chunks(4) {
            raw.extend_from_slice(&[p[2], p[1], p[0]]);
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc = !0u32;
        for &byte in &out[start..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &zlib);
    chunk(b"IEND", &[]);
    out
}
