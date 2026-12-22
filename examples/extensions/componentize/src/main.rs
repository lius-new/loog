//! Wrap a core WebAssembly module built from an example into the component Loog loads.
//!
//! `cargo run -p componentize -- in.wasm out.wasm`
fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        eprintln!("usage: componentize <module.wasm> <component.wasm>");
        std::process::exit(2);
    };
    let module = std::fs::read(&input).expect("read the module");
    let component = wit_component::ComponentEncoder::default()
        .module(&module)
        .expect("a module that imports and exports the extension world")
        .validate(true)
        .encode()
        .expect("encode the component");
    std::fs::write(&output, component).expect("write the component");
}
