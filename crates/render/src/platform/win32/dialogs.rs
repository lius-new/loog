//! The system's open and save dialogs.

use super::ffi::*;
use crate::desktop::{File, Filter};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

/// Files past this are left out: they are handed over whole, in memory.
const LARGEST: u64 = 64 << 20;

#[repr(C)]
struct OpenFileName {
    size: u32,
    owner: HWND,
    instance: HANDLE,
    filter: *const u16,
    custom_filter: *mut u16,
    max_custom_filter: u32,
    filter_index: u32,
    file: *mut u16,
    max_file: u32,
    file_title: *mut u16,
    max_file_title: u32,
    initial_dir: *const u16,
    title: *const u16,
    flags: u32,
    file_offset: u16,
    file_extension: u16,
    default_extension: *const u16,
    data: isize,
    hook: *const std::ffi::c_void,
    template: *const u16,
    reserved: *mut std::ffi::c_void,
    reserved2: u32,
    flags2: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(info: *mut OpenFileName) -> i32;
    fn GetSaveFileNameW(info: *mut OpenFileName) -> i32;
}

/// "Name\0*.a;*.b\0" for each, and a final null.
fn filter_list(filters: &[Filter]) -> Vec<u16> {
    let mut out = Vec::new();
    for f in filters {
        let patterns = if f.extensions.is_empty() {
            "*.*".to_string()
        } else {
            f.extensions.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
        };
        out.extend(wide(&f.name));
        out.extend(wide(&patterns));
    }
    out.push(0);
    out
}

fn info(owner: HWND, filter: &[u16], file: &mut [u16], flags: u32) -> OpenFileName {
    // SAFETY: a structure of integers and pointers, for which zero is unset.
    let mut info: OpenFileName = unsafe { std::mem::zeroed() };
    info.size = size_of::<OpenFileName>() as u32;
    info.owner = owner;
    info.filter = if filter.len() > 1 { filter.as_ptr() } else { null() };
    info.filter_index = 1;
    info.file = file.as_mut_ptr();
    info.max_file = file.len() as u32;
    info.custom_filter = null_mut();
    // OFN_EXPLORER, and leave the process's directory alone.
    info.flags = flags | 0x0008_0000 | 0x8;
    info
}

/// The paths in a dialog's buffer: one full path, or a directory followed by
/// names, each ended by a null.
fn paths(buffer: &[u16]) -> Vec<PathBuf> {
    let parts: Vec<String> = buffer
        .split(|&u| u == 0)
        .take_while(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .collect();
    match parts.split_first() {
        Some((only, [])) => vec![PathBuf::from(only)],
        Some((directory, names)) => names.iter().map(|n| Path::new(directory).join(n)).collect(),
        None => Vec::new(),
    }
}

/// Reads what can be read, leaving out what cannot or is too large.
pub fn read(paths: &[PathBuf]) -> Vec<File> {
    paths
        .iter()
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= LARGEST))
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().into_owned();
            Some(File { name, bytes: std::fs::read(p).ok()? })
        })
        .collect()
}

/// Blocks until the person chooses or cancels; the window stays responsive.
pub fn open(owner: HWND, multiple: bool, filters: &[Filter]) -> Vec<File> {
    let filter = filter_list(filters);
    let mut buffer = vec![0u16; 32 * 1024];
    // OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY
    let flags = 0x1000 | 0x800 | 0x4 | if multiple { 0x200 } else { 0 };
    let mut info = info(owner, &filter, &mut buffer, flags);
    if unsafe { GetOpenFileNameW(&mut info) } == 0 {
        return Vec::new();
    }
    read(&paths(&buffer))
}

/// Writes `bytes` where the person says. The name written, if any.
pub fn save(owner: HWND, suggested: &str, filters: &[Filter], bytes: &[u8]) -> Option<String> {
    let filter = filter_list(filters);
    let mut buffer = vec![0u16; 32 * 1024];
    let start = wide(suggested);
    buffer[..start.len()].copy_from_slice(&start);
    let extension = wide(filters.first().and_then(|f| f.extensions.first()).map_or("", |e| e));
    // OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY
    let mut info = info(owner, &filter, &mut buffer, 0x2 | 0x800 | 0x4);
    info.default_extension = if extension.len() > 1 { extension.as_ptr() } else { null() };
    if unsafe { GetSaveFileNameW(&mut info) } == 0 {
        return None;
    }
    let path = paths(&buffer).into_iter().next()?;
    std::fs::write(&path, bytes).ok()?;
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// The paths the person picks: files or folders, to open.
pub fn pick(owner: HWND, folder: bool, multiple: bool, filters: &[Filter]) -> Vec<PathBuf> {
    if folder {
        return pick_folder(owner).into_iter().collect();
    }
    let filter = filter_list(filters);
    let mut buffer = vec![0u16; 32 * 1024];
    // OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY
    let flags = 0x1000 | 0x800 | 0x4 | if multiple { 0x200 } else { 0 };
    let mut info = info(owner, &filter, &mut buffer, flags);
    if unsafe { GetOpenFileNameW(&mut info) } == 0 {
        return Vec::new();
    }
    paths(&buffer)
}

/// Where the person says to save; nothing is written.
pub fn pick_save(owner: HWND, suggested: &str, filters: &[Filter]) -> Option<PathBuf> {
    let filter = filter_list(filters);
    let mut buffer = vec![0u16; 32 * 1024];
    let start = wide(suggested);
    buffer[..start.len()].copy_from_slice(&start);
    // OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY
    let mut info = info(owner, &filter, &mut buffer, 0x2 | 0x800 | 0x4);
    if unsafe { GetSaveFileNameW(&mut info) } == 0 {
        return None;
    }
    paths(&buffer).into_iter().next()
}

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(memory: *mut std::ffi::c_void);
}

fn pick_folder(owner: HWND) -> Option<PathBuf> {
    const DIALOG: GUID = guid(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
    const INTERFACE: GUID = guid(0xd57c7288_d4ad_4768_be02_9d969532d960);
    // SAFETY: each method is called in its vtable slot with its own signature.
    unsafe {
        CoInitializeEx(null_mut(), 0x2);
        let dialog = Com::create("FileOpenDialog", |out| {
            CoCreateInstance(&DIALOG, null_mut(), 1, &INTERFACE, out)
        })
        .ok()?;
        let set_options: unsafe extern "system" fn(Raw, u32) -> HRESULT = dialog.method(9);
        // FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM
        set_options(dialog.raw(), 0x20 | 0x40);
        let show: unsafe extern "system" fn(Raw, HWND) -> HRESULT = dialog.method(3);
        if show(dialog.raw(), owner) < 0 {
            return None;
        }
        let result: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT = dialog.method(20);
        let item = Com::create("GetResult", |out| result(dialog.raw(), out)).ok()?;
        let name: unsafe extern "system" fn(Raw, u32, *mut *mut u16) -> HRESULT = item.method(5);
        let mut text: *mut u16 = null_mut();
        // SIGDN_FILESYSPATH
        if name(item.raw(), 0x8005_8000, &mut text) < 0 || text.is_null() {
            return None;
        }
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let path = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        CoTaskMemFree(text.cast());
        Some(PathBuf::from(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(parts: &[&str]) -> Vec<u16> {
        let mut out: Vec<u16> = parts.iter().flat_map(|p| wide(p)).collect();
        out.push(0);
        out
    }

    #[test]
    fn goal_d01_dialog_answers_are_read() {
        assert_eq!(paths(&units(&[r"C:\a\one.txt"])), [PathBuf::from(r"C:\a\one.txt")]);
        let many = paths(&units(&[r"C:\a", "one.txt", "two.txt"]));
        assert_eq!(many, [PathBuf::from(r"C:\a\one.txt"), PathBuf::from(r"C:\a\two.txt")]);
        let list = filter_list(&[Filter { name: "图片".into(), extensions: vec!["png".into(), "jpg".into()] }]);
        assert_eq!(list, units(&["图片", "*.png;*.jpg"]));
    }
}
