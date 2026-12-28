//! Hand-written bindings for the few Win32, DXGI and D3D11 entry points used.
//! Vtable slots and IIDs were taken from Windows SDK 10.0.26100 headers.

#![allow(non_snake_case, clippy::upper_case_acronyms)]

use std::ffi::c_void;
use std::ptr::NonNull;

pub type HRESULT = i32;
pub type HANDLE = *mut c_void;
pub type HWND = *mut c_void;
pub type Raw = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GUID(pub u32, pub u16, pub u16, pub [u8; 8]);

pub const fn guid(v: u128) -> GUID {
    GUID((v >> 96) as u32, (v >> 80) as u16, (v >> 64) as u16, (v as u64).to_be_bytes())
}

pub const IID_ID3D11_TEXTURE2D: GUID = guid(0x6f15aaf2_d208_4e89_9ab4_489535d34f9c);
pub const IID_IDXGI_FACTORY2: GUID = guid(0x50c83a1c_e072_4c48_87b0_3630fa36a6d0);
pub const IID_IDXGI_FACTORY6: GUID = guid(0xc1b6694f_ff09_44a9_b03c_77900a0a1d17);
pub const IID_IDXGI_ADAPTER1: GUID = guid(0x29038f61_3839_4626_91fd_086879011a05);
pub const IID_IDXGI_SWAPCHAIN2: GUID = guid(0xa8be2ac4_199f_4946_b331_79599fb98de7);
pub const IID_IDXGI_DEVICE3: GUID = guid(0x6007896c_3244_4afd_bf18_a6d3beda5023);
pub const IID_ID3D11_DEVICE_CONTEXT1: GUID = guid(0xbb2c6faa_b5fb_4082_8e6b_388b8cfa90e1);
pub const IID_IDXGI_DEVICE: GUID = guid(0x54ec77fa_1377_44e6_8c32_88fd5f44c84c);
pub const IID_IDCOMPOSITION_DEVICE: GUID = guid(0xc37ea93a_e7aa_450d_b16f_9746cb0407f3);
pub const CLSID_WIC_IMAGING_FACTORY: GUID = guid(0xcacaf262_9370_4615_a13b_9f5539da4c0a);
pub const IID_IWIC_IMAGING_FACTORY: GUID = guid(0xec5ec8a9_c395_4314_9c77_54d7a935ff70);
pub const WIC_PBGRA: GUID = guid(0x6fddc324_4e03_4bfe_b185_3d77768dc910);

/// An owned COM interface pointer.
pub struct Com(NonNull<c_void>);

impl Com {
    pub fn raw(&self) -> Raw {
        self.0.as_ptr()
    }

    /// The function in vtable slot `index`.
    ///
    /// # Safety
    /// `F` must be the exact `extern "system"` signature of that slot.
    pub unsafe fn method<F: Copy>(&self, index: usize) -> F {
        let vtbl = *(self.0.as_ptr() as *const *const *const c_void);
        std::mem::transmute_copy(&*vtbl.add(index))
    }

    /// Runs a creation call that returns an interface through an out pointer.
    pub fn create(what: &str, f: impl FnOnce(*mut Raw) -> HRESULT) -> Result<Com, String> {
        let mut out: Raw = std::ptr::null_mut();
        let hr = f(&mut out);
        match NonNull::new(out) {
            Some(p) if hr >= 0 => Ok(Com(p)),
            _ => Err(format!("{what} failed: {hr:#010x}")),
        }
    }

    /// Takes a new reference to an interface someone else owns.
    pub fn retain(raw: Raw) -> Option<Com> {
        let com = Com(NonNull::new(raw)?);
        unsafe {
            let add: unsafe extern "system" fn(Raw) -> u32 = com.method(1);
            add(raw);
        }
        Some(com)
    }

    pub fn query(&self, iid: &GUID) -> Result<Com, String> {
        unsafe {
            let f: unsafe extern "system" fn(Raw, *const GUID, *mut Raw) -> HRESULT = self.method(0);
            Com::create("QueryInterface", |out| f(self.raw(), iid, out))
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let f: unsafe extern "system" fn(Raw) -> u32 = self.method(2);
            f(self.raw());
        }
    }
}

// ---- DXGI / D3D11 structures ----------------------------------------------

#[repr(C)]
pub struct DXGI_SAMPLE_DESC {
    pub Count: u32,
    pub Quality: u32,
}

#[repr(C)]
pub struct DXGI_SWAP_CHAIN_DESC1 {
    pub Width: u32,
    pub Height: u32,
    pub Format: u32,
    pub Stereo: i32,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub BufferUsage: u32,
    pub BufferCount: u32,
    pub Scaling: u32,
    pub SwapEffect: u32,
    pub AlphaMode: u32,
    pub Flags: u32,
}

#[repr(C)]
pub struct DXGI_PRESENT_PARAMETERS {
    pub DirtyRectsCount: u32,
    pub pDirtyRects: *const c_void,
    pub pScrollRect: *const c_void,
    pub pScrollOffset: *const c_void,
}

#[repr(C)]
pub struct DXGI_ADAPTER_DESC1 {
    pub Description: [u16; 128],
    pub VendorId: u32,
    pub DeviceId: u32,
    pub SubSysId: u32,
    pub Revision: u32,
    pub DedicatedVideoMemory: usize,
    pub DedicatedSystemMemory: usize,
    pub SharedSystemMemory: usize,
    pub AdapterLuid: [u32; 2],
    pub Flags: u32,
}

#[repr(C)]
pub struct D3D11_BUFFER_DESC {
    pub ByteWidth: u32,
    pub Usage: u32,
    pub BindFlags: u32,
    pub CPUAccessFlags: u32,
    pub MiscFlags: u32,
    pub StructureByteStride: u32,
}

#[repr(C)]
pub struct D3D11_TEXTURE2D_DESC {
    pub Width: u32,
    pub Height: u32,
    pub MipLevels: u32,
    pub ArraySize: u32,
    pub Format: u32,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub Usage: u32,
    pub BindFlags: u32,
    pub CPUAccessFlags: u32,
    pub MiscFlags: u32,
}

#[repr(C)]
pub struct D3D11_INPUT_ELEMENT_DESC {
    pub SemanticName: *const u8,
    pub SemanticIndex: u32,
    pub Format: u32,
    pub InputSlot: u32,
    pub AlignedByteOffset: u32,
    pub InputSlotClass: u32,
    pub InstanceDataStepRate: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct D3D11_RENDER_TARGET_BLEND_DESC {
    pub BlendEnable: i32,
    pub SrcBlend: u32,
    pub DestBlend: u32,
    pub BlendOp: u32,
    pub SrcBlendAlpha: u32,
    pub DestBlendAlpha: u32,
    pub BlendOpAlpha: u32,
    pub RenderTargetWriteMask: u8,
}

#[repr(C)]
pub struct D3D11_BLEND_DESC {
    pub AlphaToCoverageEnable: i32,
    pub IndependentBlendEnable: i32,
    pub RenderTarget: [D3D11_RENDER_TARGET_BLEND_DESC; 8],
}

#[repr(C)]
pub struct D3D11_RASTERIZER_DESC {
    pub FillMode: u32,
    pub CullMode: u32,
    pub FrontCounterClockwise: i32,
    pub DepthBias: i32,
    pub DepthBiasClamp: f32,
    pub SlopeScaledDepthBias: f32,
    pub DepthClipEnable: i32,
    pub ScissorEnable: i32,
    pub MultisampleEnable: i32,
    pub AntialiasedLineEnable: i32,
}

#[repr(C)]
pub struct D3D11_VIEWPORT {
    pub TopLeftX: f32,
    pub TopLeftY: f32,
    pub Width: f32,
    pub Height: f32,
    pub MinDepth: f32,
    pub MaxDepth: f32,
}

#[repr(C)]
pub struct D3D11_MAPPED_SUBRESOURCE {
    pub pData: *mut c_void,
    pub RowPitch: u32,
    pub DepthPitch: u32,
}

#[repr(C)]
pub struct D3D11_BOX {
    pub left: u32,
    pub top: u32,
    pub front: u32,
    pub right: u32,
    pub bottom: u32,
    pub back: u32,
}

/// The buffer form of the union; the other members are no larger.
#[repr(C)]
pub struct D3D11_SHADER_RESOURCE_VIEW_DESC {
    pub Format: u32,
    pub ViewDimension: u32,
    pub FirstElement: u32,
    pub NumElements: u32,
    pub unused: [u32; 2],
}

#[repr(C)]
pub struct MARGINS {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

#[link(name = "dcomp")]
extern "system" {
    pub fn DCompositionCreateDevice(dxgi: Raw, iid: *const GUID, device: *mut Raw) -> HRESULT;
}

// ---- input method -----------------------------------------------------------

#[repr(C)]
pub struct COMPOSITIONFORM {
    pub dwStyle: u32,
    pub ptCurrentPos: POINT,
    pub rcArea: RECT,
}

#[repr(C)]
pub struct CANDIDATEFORM {
    pub dwIndex: u32,
    pub dwStyle: u32,
    pub ptCurrentPos: POINT,
    pub rcArea: RECT,
}

#[link(name = "imm32")]
extern "system" {
    pub fn ImmGetContext(hwnd: HWND) -> HANDLE;
    pub fn ImmReleaseContext(hwnd: HWND, context: HANDLE) -> i32;
    pub fn ImmAssociateContextEx(hwnd: HWND, context: HANDLE, flags: u32) -> i32;
    /// Returns the size in bytes of the string or value asked for.
    pub fn ImmGetCompositionStringW(
        context: HANDLE,
        index: u32,
        buffer: *mut c_void,
        size: u32,
    ) -> i32;
    pub fn ImmSetCompositionWindow(context: HANDLE, form: *const COMPOSITIONFORM) -> i32;
    pub fn ImmSetCandidateWindow(context: HANDLE, form: *const CANDIDATEFORM) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    pub fn DwmSetWindowAttribute(hwnd: HWND, attribute: u32, value: *const c_void, size: u32) -> HRESULT;
    pub fn DwmExtendFrameIntoClientArea(hwnd: HWND, margins: *const MARGINS) -> HRESULT;
}

#[link(name = "d3d11")]
extern "system" {
    pub fn D3D11CreateDevice(
        adapter: Raw,
        driver_type: u32,
        software: HANDLE,
        flags: u32,
        feature_levels: *const u32,
        count: u32,
        sdk_version: u32,
        device: *mut Raw,
        feature_level: *mut u32,
        context: *mut Raw,
    ) -> HRESULT;
}

#[link(name = "dxgi")]
extern "system" {
    pub fn CreateDXGIFactory2(flags: u32, riid: *const GUID, factory: *mut Raw) -> HRESULT;
}

#[repr(C)]
pub struct D3D11_SAMPLER_DESC {
    pub Filter: u32,
    pub AddressU: u32,
    pub AddressV: u32,
    pub AddressW: u32,
    pub MipLODBias: f32,
    pub MaxAnisotropy: u32,
    pub ComparisonFunc: u32,
    pub BorderColor: [f32; 4],
    pub MinLOD: f32,
    pub MaxLOD: f32,
}

#[link(name = "ole32")]
extern "system" {
    pub fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> HRESULT;
    pub fn CoUninitialize();
    pub fn CoCreateInstance(
        clsid: *const GUID,
        outer: Raw,
        context: u32,
        iid: *const GUID,
        out: *mut Raw,
    ) -> HRESULT;
}

// ---- window management ------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: u32,
    pub wParam: usize,
    pub lParam: isize,
    pub time: u32,
    pub pt: POINT,
}

pub type WNDPROC = unsafe extern "system" fn(HWND, u32, usize, isize) -> isize;

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: u32,
    pub style: u32,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HANDLE,
    pub hIcon: HANDLE,
    pub hCursor: HANDLE,
    pub hbrBackground: HANDLE,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HANDLE,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HANDLE,
    pub fErase: i32,
    pub rcPaint: RECT,
    pub fRestore: i32,
    pub fIncUpdate: i32,
    pub rgbReserved: [u8; 32],
}

#[repr(C)]
pub struct TRACKMOUSEEVENT {
    pub cbSize: u32,
    pub dwFlags: u32,
    pub hwndTrack: HWND,
    pub dwHoverTime: u32,
}

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(class: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: HWND,
        menu: HANDLE,
        instance: HANDLE,
        param: *const c_void,
    ) -> HWND;
    pub fn DefWindowProcW(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize;
    pub fn DestroyWindow(hwnd: HWND) -> i32;
    pub fn ShowWindow(hwnd: HWND, cmd: i32) -> i32;
    pub fn PeekMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32, remove: u32) -> i32;
    pub fn TranslateMessage(msg: *const MSG) -> i32;
    pub fn DispatchMessageW(msg: *const MSG) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn MsgWaitForMultipleObjectsEx(
        count: u32,
        handles: *const HANDLE,
        milliseconds: u32,
        wake_mask: u32,
        flags: u32,
    ) -> u32;
    pub fn SetWindowLongPtrW(hwnd: HWND, index: i32, value: isize) -> isize;
    pub fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> i32;
    pub fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
    pub fn OpenClipboard(owner: HWND) -> i32;
    pub fn CloseClipboard() -> i32;
    pub fn EmptyClipboard() -> i32;
    pub fn IsClipboardFormatAvailable(format: u32) -> i32;
    pub fn GetClipboardData(format: u32) -> HANDLE;
    pub fn SetClipboardData(format: u32, block: HANDLE) -> HANDLE;
    pub fn PostMessageW(hwnd: HWND, msg: u32, w: usize, l: isize) -> i32;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
    pub fn GetDoubleClickTime() -> u32;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn BeginPaint(hwnd: HWND, paint: *mut PAINTSTRUCT) -> HANDLE;
    pub fn EndPaint(hwnd: HWND, paint: *const PAINTSTRUCT) -> i32;
    pub fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> i32;
    pub fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    pub fn GetDpiForWindow(hwnd: HWND) -> u32;
    pub fn GetDpiForSystem() -> u32;
    pub fn AdjustWindowRectExForDpi(rect: *mut RECT, style: u32, menu: i32, ex: u32, dpi: u32) -> i32;
    pub fn SetWindowPos(hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    pub fn LoadCursorW(instance: HANDLE, name: *const u16) -> HANDLE;
    pub fn SetCursor(cursor: HANDLE) -> HANDLE;
    pub fn ScreenToClient(hwnd: HWND, point: *mut POINT) -> i32;
    pub fn GetCursorPos(point: *mut POINT) -> i32;
    pub fn FillRect(dc: HANDLE, area: *const RECT, brush: HANDLE) -> i32;
    pub fn WindowFromPoint(point: POINT) -> HWND;
    pub fn SetCapture(hwnd: HWND) -> HWND;
    pub fn ReleaseCapture() -> i32;
    pub fn TrackMouseEvent(event: *mut TRACKMOUSEEVENT) -> i32;
}

#[repr(C)]
#[derive(Default)]
pub struct PROCESS_MEMORY_COUNTERS_EX {
    pub cb: u32,
    pub PageFaultCount: u32,
    pub PeakWorkingSetSize: usize,
    pub WorkingSetSize: usize,
    pub QuotaPeakPagedPoolUsage: usize,
    pub QuotaPagedPoolUsage: usize,
    pub QuotaPeakNonPagedPoolUsage: usize,
    pub QuotaNonPagedPoolUsage: usize,
    pub PagefileUsage: usize,
    pub PeakPagefileUsage: usize,
    pub PrivateUsage: usize,
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> HANDLE;
    pub fn Sleep(milliseconds: u32);
    pub fn GlobalAlloc(flags: u32, bytes: usize) -> HANDLE;
    pub fn GlobalFree(block: HANDLE) -> HANDLE;
    pub fn GlobalLock(block: HANDLE) -> *mut c_void;
    pub fn GlobalUnlock(block: HANDLE) -> i32;
    pub fn GlobalSize(block: HANDLE) -> usize;
    pub fn WaitForSingleObject(handle: HANDLE, milliseconds: u32) -> u32;
    pub fn CloseHandle(handle: HANDLE) -> i32;
    pub fn CreateWaitableTimerExW(
        attributes: *const c_void,
        name: *const u16,
        flags: u32,
        access: u32,
    ) -> HANDLE;
    /// `due` is in 100 ns units, negative for a relative time.
    pub fn SetWaitableTimer(
        timer: HANDLE,
        due: *const i64,
        period: i32,
        routine: *const c_void,
        argument: *const c_void,
        resume: i32,
    ) -> i32;
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn K32GetProcessMemoryInfo(
        process: HANDLE,
        counters: *mut PROCESS_MEMORY_COUNTERS_EX,
        size: u32,
    ) -> i32;
}

// ---- GDI text ---------------------------------------------------------------

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateCompatibleDC(dc: HANDLE) -> HANDLE;
    pub fn DeleteDC(dc: HANDLE) -> i32;
    pub fn SelectObject(dc: HANDLE, object: HANDLE) -> HANDLE;
    pub fn DeleteObject(object: HANDLE) -> i32;
    pub fn CreateSolidBrush(color: u32) -> HANDLE;
    pub fn GetTextFaceW(dc: HANDLE, count: i32, name: *mut u16) -> i32;
    pub fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        char_set: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face: *const u16,
    ) -> HANDLE;
    pub fn GetFontData(dc: HANDLE, table: u32, offset: u32, buffer: *mut c_void, size: u32) -> u32;
    pub fn GetGlyphIndicesW(dc: HANDLE, text: *const u16, count: i32, out: *mut u16, flags: u32) -> u32;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
