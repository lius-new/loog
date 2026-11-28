//! Reading what the application thread is doing while it is blocked: its call stack,
//! with function names, taken from another thread. For the opt-in timing log only
//! (see [`super::perf`]); Windows only, and nothing here runs unless timing is on.
use std::sync::OnceLock;

/// The calling thread, to be sampled later from another.
pub(crate) struct Target {
    handle: isize,
}

impl Target {
    /// Opens the current thread for sampling.
    pub(crate) fn current() -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThreadId, OpenThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION,
            THREAD_SUSPEND_RESUME,
        };
        let handle = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                GetCurrentThreadId(),
            )
        };
        (!handle.is_null()).then_some(Self {
            handle: handle as isize,
        })
    }

    /// The names of the functions on the thread's stack, innermost first, at most
    /// `limit` of them. The thread is stopped for as long as that takes.
    pub(crate) fn stack(&self, limit: usize) -> Vec<String> {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            AddrModeFlat, CONTEXT, GetThreadContext, STACKFRAME64, StackWalk64,
            SymFunctionTableAccess64, SymGetModuleBase64,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, ResumeThread, SuspendThread,
        };
        const AMD64: u32 = 0x8664;
        const CONTEXT_FULL: u32 = 0x10000B;
        symbols();
        let handle = self.handle as *mut core::ffi::c_void;
        let mut addresses = Vec::new();
        unsafe {
            if SuspendThread(handle) == u32::MAX {
                return Vec::new();
            }
            let mut context: CONTEXT = std::mem::zeroed();
            context.ContextFlags = CONTEXT_FULL;
            let got = GetThreadContext(handle, &mut context);
            if got == 0 {
                let error = windows_sys::Win32::Foundation::GetLastError();
                ResumeThread(handle);
                return vec![format!("could not read the thread context (error {error})")];
            }
            if got != 0 {
                let mut frame: STACKFRAME64 = std::mem::zeroed();
                frame.AddrPC.Offset = context.Rip;
                frame.AddrPC.Mode = AddrModeFlat;
                frame.AddrFrame.Offset = context.Rbp;
                frame.AddrFrame.Mode = AddrModeFlat;
                frame.AddrStack.Offset = context.Rsp;
                frame.AddrStack.Mode = AddrModeFlat;
                let process = GetCurrentProcess();
                while addresses.len() < limit {
                    let walked = StackWalk64(
                        AMD64,
                        process,
                        handle,
                        &mut frame,
                        &mut context as *mut CONTEXT as *mut core::ffi::c_void,
                        None,
                        Some(SymFunctionTableAccess64),
                        Some(SymGetModuleBase64),
                        None,
                    );
                    if walked == 0 || frame.AddrPC.Offset == 0 {
                        break;
                    }
                    addresses.push(frame.AddrPC.Offset);
                }
            }
            ResumeThread(handle);
        }
        if addresses.is_empty() {
            return vec!["the stack could not be walked".to_owned()];
        }
        addresses.into_iter().map(name_of).collect()
    }
}

/// Loads the symbols of the program now, which takes long (the debug build's are
/// large), so that sampling later is quick.
pub(crate) fn warm_up() {
    symbols();
    let _ = name_of(warm_up as *const () as usize as u64);
}

/// Loads the symbols of the process once.
fn symbols() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SYMOPT_DEFERRED_LOADS, SymInitialize, SymSetOptions,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    static LOADED: OnceLock<()> = OnceLock::new();
    LOADED.get_or_init(|| unsafe {
        SymSetOptions(SYMOPT_DEFERRED_LOADS | 0x2);
        SymInitialize(GetCurrentProcess(), std::ptr::null(), 1);
    });
}

fn name_of(address: u64) -> String {
    use windows_sys::Win32::System::Diagnostics::Debug::{SYMBOL_INFO, SymFromAddr};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const NAME_CAPACITY: usize = 256;
    #[repr(C)]
    struct Buffer {
        info: SYMBOL_INFO,
        name: [u8; NAME_CAPACITY],
    }
    unsafe {
        let mut buffer: Buffer = std::mem::zeroed();
        buffer.info.SizeOfStruct = std::mem::size_of::<SYMBOL_INFO>() as u32;
        buffer.info.MaxNameLen = NAME_CAPACITY as u32;
        let mut displacement = 0u64;
        if SymFromAddr(
            GetCurrentProcess(),
            address,
            &mut displacement,
            &mut buffer.info,
        ) != 0
        {
            let length = (buffer.info.NameLen as usize).min(NAME_CAPACITY);
            let bytes = std::slice::from_raw_parts(buffer.info.Name.as_ptr() as *const u8, length);
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            // Not resolved here: say where it is in the program, to be looked up in its
            // symbol file afterwards.
            use windows_sys::Win32::System::Diagnostics::Debug::SymGetModuleBase64;
            let process = GetCurrentProcess();
            let program = SymGetModuleBase64(process, name_of as *const () as usize as u64);
            let module = SymGetModuleBase64(process, address);
            if module != 0 && module == program {
                format!("Loog+{:#x}", address - module)
            } else {
                format!("{address:#x}")
            }
        }
    }
}
