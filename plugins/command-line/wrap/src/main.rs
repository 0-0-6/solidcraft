//! Wraps a core WebAssembly module as a component, as `wasm-tools component new` does.
fn main() {
    let mut args = std::env::args().skip(1);
    let (input, output) = (args.next().expect("module path"), args.next().expect("component path"));
    let module = std::fs::read(&input).expect("read the module");
    let component = wit_component::ComponentEncoder::default().module(&module).and_then(|e| e.validate(true).encode()).expect("wrap as a component");
    std::fs::write(&output, component).expect("write the component");
    println!("{output}: {} bytes", std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0));
}
