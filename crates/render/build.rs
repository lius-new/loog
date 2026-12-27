//! Compiles the HLSL at build time, so the shipped binary neither loads the
//! shader compiler nor spends start-up time in it.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/shaders/scene.hlsl");
    println!("cargo:rerun-if-changed=src/shaders/effects.hlsl");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        fxc::compile_all();
        #[cfg(not(windows))]
        panic!("building the Windows backend needs a Windows host (d3dcompiler)");
    }
}

#[cfg(windows)]
mod fxc {
    use std::ffi::{c_void, CStr};
    use std::ptr::{null, null_mut};

    #[link(name = "d3dcompiler")]
    extern "system" {
        fn D3DCompile(
            data: *const u8,
            size: usize,
            name: *const u8,
            defines: *const c_void,
            include: *const c_void,
            entry: *const u8,
            target: *const u8,
            flags1: u32,
            flags2: u32,
            code: *mut *mut c_void,
            errors: *mut *mut c_void,
        ) -> i32;
    }

    const OPTIMIZATION_LEVEL3: u32 = 1 << 15;

    pub fn compile_all() {
        let out = std::env::var("OUT_DIR").unwrap();
        let shaders: [(&str, &[(&str, &str, &str)]); 2] = [
            ("scene", &[("vs\0", "vs_5_0\0", "vs.cso"), ("ps\0", "ps_5_0\0", "ps.cso")]),
            (
                "effects",
                &[
                    ("vs\0", "vs_5_0\0", "effect_vs.cso"),
                    ("ps_copy\0", "ps_5_0\0", "copy.cso"),
                    ("ps_blur\0", "ps_5_0\0", "blur.cso"),
                    ("ps_layer\0", "ps_5_0\0", "layer.cso"),
                    ("ps_blend\0", "ps_5_0\0", "blend.cso"),
                    ("ps_shadow\0", "ps_5_0\0", "shadow.cso"),
                    ("ps_glass\0", "ps_5_0\0", "glass.cso"),
                ],
            ),
        ];
        for (name, entries) in shaders {
            let source = std::fs::read(format!("src/shaders/{name}.hlsl")).expect("read shader");
            for &(entry, target, file) in entries {
                let bytes = compile(&source, entry, target);
                std::fs::write(format!("{out}/{file}"), bytes).expect("write bytecode");
            }
        }
    }

    fn compile(source: &[u8], entry: &str, target: &str) -> Vec<u8> {
        let mut code = null_mut();
        let mut errors = null_mut();
        unsafe {
            let hr = D3DCompile(
                source.as_ptr(),
                source.len(),
                c"scene.hlsl".as_ptr().cast(),
                null(),
                null(),
                entry.as_ptr(),
                target.as_ptr(),
                OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                &mut errors,
            );
            if hr < 0 {
                let message = if errors.is_null() {
                    String::from("no message")
                } else {
                    CStr::from_ptr(blob_pointer(errors).cast()).to_string_lossy().into_owned()
                };
                panic!("shader compile failed ({hr:#x}): {message}");
            }
            std::slice::from_raw_parts(blob_pointer(code).cast::<u8>(), blob_size(code)).to_vec()
        }
    }

    // ID3DBlob: GetBufferPointer is vtable slot 3, GetBufferSize slot 4.
    unsafe fn blob_pointer(blob: *mut c_void) -> *mut c_void {
        let vtbl = *(blob as *const *const *const c_void);
        let f: unsafe extern "system" fn(*mut c_void) -> *mut c_void =
            std::mem::transmute(*vtbl.add(3));
        f(blob)
    }

    unsafe fn blob_size(blob: *mut c_void) -> usize {
        let vtbl = *(blob as *const *const *const c_void);
        let f: unsafe extern "system" fn(*mut c_void) -> usize = std::mem::transmute(*vtbl.add(4));
        f(blob)
    }
}
