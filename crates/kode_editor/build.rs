// @author kongweiguang

//! Builds the vendored MIT `tree-sitter 0.26.11` pure-C runtime directly without the Rust
//! wrapper crate, avoiding `regex` and `serde_json` dependency bloat.

use std::path::PathBuf;

fn main() {
    let manifest_dir = match std::env::var_os("CARGO_MANIFEST_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => panic!("CARGO_MANIFEST_DIR must be set by Cargo"),
    };
    let root = manifest_dir.join("vendor").join("tree-sitter");
    let src = root.join("src");
    let include = root.join("include");
    let wasm = src.join("wasm");
    let lib_c = src.join("lib.c");

    println!("cargo:rerun-if-changed={}", lib_c.display());
    println!("cargo:rerun-if-changed={}", include.join("tree_sitter").join("api.h").display());
    if let Ok(entries) = std::fs::read_dir(&src) {
        for entry in entries.flatten() {
            println!("cargo:rerun-if-changed={}", entry.path().display());
        }
    }

    cc::Build::new()
        .std("c11")
        .opt_level_str("s")
        .include(&src)
        .include(&wasm)
        .include(&include)
        .define("_POSIX_C_SOURCE", "200112L")
        .define("_DEFAULT_SOURCE", None)
        .flag_if_supported("-fvisibility=hidden")
        .warnings(false)
        .file(&lib_c)
        .compile("tree-sitter");
}
