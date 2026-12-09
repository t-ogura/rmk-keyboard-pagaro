//! Build script: the `memory.x` linker script and the Vial keyboard
//! definition (vial.json, minified and XZ-compressed into the firmware).

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

use const_gen::*;
use xz2::read::XzEncoder;

/// Vial caches a keyboard's definition against this id, so it must be unique
/// per keyboard and per layout. "AGARMINI".
const VIAL_KEYBOARD_ID: [u8; 8] = *b"AGARMINI";

fn main() {
    println!("cargo:rerun-if-changed=vial.json");
    generate_vial_config();

    let out = &PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=memory.x");

    println!("cargo:rustc-link-arg=--nmagic");
    println!("cargo:rustc-link-arg=-Tlink.x");
    // defmt's linker script exists only when defmt is built (feature `swd-log`).
    if env::var_os("CARGO_FEATURE_SWD_LOG").is_some() {
        println!("cargo:rustc-link-arg=-Tdefmt.x");
    }
}

fn generate_vial_config() {
    let out_file = Path::new(&env::var_os("OUT_DIR").unwrap()).join("config_generated.rs");

    let mut content = String::new();
    File::open("vial.json")
        .expect("vial.json not found")
        .read_to_string(&mut content)
        .expect("cannot read vial.json");

    let vial_cfg = json::stringify(json::parse(&content).expect("vial.json is not valid JSON"));
    let mut keyboard_def_compressed: Vec<u8> = Vec::new();
    XzEncoder::new(vial_cfg.as_bytes(), 6)
        .read_to_end(&mut keyboard_def_compressed)
        .unwrap();

    let keyboard_id: Vec<u8> = VIAL_KEYBOARD_ID.to_vec();
    let const_declarations = [
        const_declaration!(pub VIAL_KEYBOARD_DEF = keyboard_def_compressed),
        const_declaration!(pub VIAL_KEYBOARD_ID = keyboard_id),
    ]
    .map(|s| "#[allow(clippy::redundant_static_lifetimes)]\n".to_owned() + s.as_str())
    .join("\n");
    fs::write(out_file, const_declarations).unwrap();
}
