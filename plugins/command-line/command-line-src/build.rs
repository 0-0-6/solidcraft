//! Hands the crate the command ids the manifest lists, so the panel completes exactly what it
//! may run.
use std::{env, fs, path::Path};

fn main() {
    let manifest = Path::new("../command-line/plugin.json");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let text = fs::read_to_string(manifest).expect("../command-line/plugin.json");
    let json: serde_json::Value = serde_json::from_str(&text).expect("plugin.json is JSON");
    let ids: Vec<String> = json["runtime"]["commands"].as_array().expect("runtime.commands").iter().filter_map(|c| c.as_str().map(String::from)).collect();
    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("commands.rs");
    fs::write(out, format!("pub const COMMANDS: &[&str] = &{ids:?};\n")).expect("write commands.rs");
}
