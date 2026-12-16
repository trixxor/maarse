//! Our own linker scripts (see `ld/README.md`).

fn main() {
    println!("cargo:rustc-link-search={}/ld", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed=ld");
}
