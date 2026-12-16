//! maarse-uf2: makes a UF2 file from the firmware's ELF file, so it can
//! be dragged onto the board's USB drive. No external tools.
//!
//!   maarse-uf2 <firmware.elf> <out.uf2> [--guard <guard.elf>] [family-id, default 0xADA52840]
//!
//! The nRF52840 firmware needs its boot guard (firmware/nrf-boot) in the same
//! file: `--guard` puts it in front, with an erased swap state page.
#![forbid(unsafe_code)]

use std::fs;

use maarse_uf2::{join_guard, load_segments, to_uf2};

fn fail(message: String) -> ! {
    eprintln!("Error: {message}");
    std::process::exit(1);
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    let mut guard = None;
    if let Some(i) = args.iter().position(|a| a == "--guard") {
        args.remove(i);
        if i < args.len() {
            guard = Some(args.remove(i));
        }
    }
    if args.len() < 3 {
        eprintln!("Usage: maarse-uf2 <firmware.elf> <out.uf2> [--guard <guard.elf>] [family-id]");
        std::process::exit(2);
    }
    let family = args
        .get(3)
        .map(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).expect("invalid family id"))
        .unwrap_or(0xADA5_2840);
    let read = |path: &str| {
        let elf = fs::read(path).unwrap_or_else(|e| fail(format!("Could not read {path}: {e}")));
        load_segments(&elf).unwrap_or_else(|e| fail(format!("{path}: {e}")))
    };
    let mut segs = read(&args[1]);
    let app_start = segs.iter().map(|s| s.0).min().unwrap_or(0);
    match &guard {
        Some(g) => segs = join_guard(&read(g), &segs).unwrap_or_else(|e| fail(e)),
        None if app_start == maarse_nrfboot::map::APP => fail("this app needs its boot guard: add --guard <guard.elf>".into()),
        None => {}
    }
    let uf2 = to_uf2(&segs, family);
    fs::write(&args[2], &uf2).expect("could not write the UF2 file");
    let start = segs.iter().map(|s| s.0).min().unwrap_or(0);
    println!(
        "{}: {} blocks, starting at 0x{start:X}",
        args[2],
        uf2.len() / 512
    );
}
