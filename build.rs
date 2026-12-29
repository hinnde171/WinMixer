use std::env;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let manifest_path = manifest_dir.join("app.manifest");
    println!("cargo:rerun-if-changed={}", manifest_path.display());
    println!("cargo:rustc-link-arg-bin=WinMixer=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=WinMixer=/MANIFESTINPUT:{}",
        manifest_path.display()
    );
}
