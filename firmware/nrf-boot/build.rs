//! Places the boot guard: one page right after the MBR (see maarse-nrfboot).
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // Same numbers as maarse_nrfboot::map; the guard checks them at compile time.
    fs::write(
        out.join("memory.x"),
        "MEMORY\n{\n  FLASH : ORIGIN = 0x1000, LENGTH = 0x1000\n  RAM : ORIGIN = 0x20000008, LENGTH = 0x3FFF8\n}\n",
    )
    .unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-arg=--nmagic");
    println!("cargo:rustc-link-arg=-Tlink.x");
}
