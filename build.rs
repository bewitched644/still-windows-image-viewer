fn main() {
    println!("cargo:rerun-if-changed=assets/brand/still.rc");
    println!("cargo:rerun-if-changed=assets/brand/still.ico");
    #[cfg(target_os = "windows")]
    {
        let _ = embed_resource::compile("assets/brand/still.rc", embed_resource::NONE);
        // rustc otherwise emits /EXPORT without PRIVATE for the two COM entry
        // points, which makes link.exe warn LNK4104 for every cdylib build.
        println!("cargo:rerun-if-changed=assets/tools/still_thumbnail.def");
        println!("cargo:rustc-cdylib-link-arg=/DEF:assets/tools/still_thumbnail.def");
    }
}
