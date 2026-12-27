//! Image decoding through the Windows Imaging Component (PNG, JPEG, BMP, GIF,
//! TIFF). Its DLL is only loaded once an encoded image is actually drawn.

use super::ffi::*;
use crate::image::{Source, MAX_IMAGE_SIDE};
use std::ptr::{null, null_mut};

/// Premultiplied BGRA, the layout the textures use.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub fn load(source: &Source) -> Result<Bitmap, String> {
    match source {
        Source::Encoded(bytes) => unsafe {
            // Balanced per image, so COM and the codecs can leave memory
            // again. A failure means the thread already uses the other mode.
            let initialised = CoInitializeEx(null_mut(), 0x2) >= 0;
            let bitmap = decode(bytes);
            if initialised {
                CoUninitialize();
            }
            bitmap
        },
        Source::Pixels { width, height, generate } => {
            check_size(*width, *height)?;
            let mut pixels = generate();
            if pixels.len() != *width as usize * *height as usize * 4 {
                return Err(format!("image generator returned {} bytes", pixels.len()));
            }
            for p in pixels.chunks_exact_mut(4) {
                let a = u16::from(p[3]);
                let scale = |v: u8| ((u16::from(v) * a + 127) / 255) as u8;
                (p[0], p[1], p[2]) = (scale(p[2]), scale(p[1]), scale(p[0]));
            }
            Ok(Bitmap { width: *width, height: *height, bgra: pixels })
        }
    }
}

fn check_size(width: u32, height: u32) -> Result<(), String> {
    if (1..=MAX_IMAGE_SIDE).contains(&width) && (1..=MAX_IMAGE_SIDE).contains(&height) {
        Ok(())
    } else {
        Err(format!("unsupported image size {width}x{height}"))
    }
}

fn check(what: &str, hr: HRESULT) -> Result<(), String> {
    if hr < 0 {
        Err(format!("{what} failed: {hr:#010x}"))
    } else {
        Ok(())
    }
}

unsafe fn decode(bytes: &[u8]) -> Result<Bitmap, String> {
    let factory = Com::create("WIC factory", |out| {
        CoCreateInstance(&CLSID_WIC_IMAGING_FACTORY, null_mut(), 1, &IID_IWIC_IMAGING_FACTORY, out)
    })?;

    type Make = unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT;
    let create_stream: Make = factory.method(14);
    let stream = Com::create("CreateStream", |out| create_stream(factory.raw(), out))?;
    // The stream reads `bytes` in place; it is dropped before this returns.
    let from_memory: unsafe extern "system" fn(Raw, *const u8, u32) -> HRESULT = stream.method(16);
    let length = u32::try_from(bytes.len()).map_err(|_| "image file too large")?;
    check("InitializeFromMemory", from_memory(stream.raw(), bytes.as_ptr(), length))?;

    let create_decoder: unsafe extern "system" fn(
        Raw,
        Raw,
        *const GUID,
        u32,
        *mut Raw,
    ) -> HRESULT = factory.method(4);
    let decoder = Com::create("unrecognised image", |out| {
        create_decoder(factory.raw(), stream.raw(), null(), 0, out)
    })?;
    let get_frame: unsafe extern "system" fn(Raw, u32, *mut Raw) -> HRESULT = decoder.method(13);
    let frame = Com::create("GetFrame", |out| get_frame(decoder.raw(), 0, out))?;

    let create_converter: Make = factory.method(10);
    let converter =
        Com::create("CreateFormatConverter", |out| create_converter(factory.raw(), out))?;
    let initialize: unsafe extern "system" fn(
        Raw,
        Raw,
        *const GUID,
        u32,
        Raw,
        f64,
        u32,
    ) -> HRESULT = converter.method(8);
    check(
        "format conversion",
        initialize(converter.raw(), frame.raw(), &WIC_PBGRA, 0, null_mut(), 0.0, 0),
    )?;

    let get_size: unsafe extern "system" fn(Raw, *mut u32, *mut u32) -> HRESULT =
        converter.method(3);
    let (mut width, mut height) = (0, 0);
    check("GetSize", get_size(converter.raw(), &mut width, &mut height))?;
    check_size(width, height)?;

    let copy: unsafe extern "system" fn(Raw, *const RECT, u32, u32, *mut u8) -> HRESULT =
        converter.method(7);
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    check(
        "CopyPixels",
        copy(converter.raw(), null(), width * 4, bgra.len() as u32, bgra.as_mut_ptr()),
    )?;
    Ok(Bitmap { width, height, bgra })
}
