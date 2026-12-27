#![warn(clippy::pedantic)]

use std::env;
use std::fs;
use std::path::Path;

use harper_deflate::Level;

const THESAURUS_PATH: &str = "thesaurus.txt";

fn main() {
    println!("cargo::rerun-if-changed={THESAURUS_PATH}");
    let out_dir = env::var_os("OUT_DIR").unwrap();
    let dest_path = Path::new(&out_dir).join("compressed-thesaurus.deflate");

    let thesaurus = fs::read(THESAURUS_PATH).expect("Thesaurus file exists");

    // Use faster matching to speed up debug builds.
    let level = match env::var("OPT_LEVEL").unwrap().as_str() {
        "3" | "2" | "s" | "z" => Level::Best, // 8.87 MiB
        _ => Level::Fast,                     // 9.42 MiB
    };

    fs::write(dest_path, harper_deflate::deflate(&thesaurus, level))
        .expect("Able to write compressed thesaurus");
}
