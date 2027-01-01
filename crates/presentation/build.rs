use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/composite.hlsl");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let shader = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("src/composite.hlsl");
    let fxc = find_fxc();
    for (entry, profile, output) in [
        ("composite_vertex", "vs_4_1", "composite_vertex.cso"),
        ("composite_fragment", "ps_4_1", "composite_fragment.cso"),
    ] {
        let status = Command::new(&fxc)
            .args(["/nologo", "/O3", "/T", profile, "/E", entry, "/Fo"])
            .arg(out_dir.join(output))
            .arg(&shader)
            .status()
            .unwrap_or_else(|error| panic!("failed to launch fxc: {error}"));
        assert!(status.success(), "fxc failed for {entry}");
    }
}

fn find_fxc() -> PathBuf {
    if let Ok(path) = env::var("GPUI_FXC_PATH")
        && PathBuf::from(&path).is_file()
    {
        return PathBuf::from(path);
    }
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let sdk = find_msvc_tools::find_windows_sdk(&arch).expect("Windows SDK for fxc.exe");
    sdk.path()
        .map(|directory| directory.join("fxc.exe"))
        .find(|path| path.is_file())
        .expect("fxc.exe in Windows SDK")
}
