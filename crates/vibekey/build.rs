// Embeds the icon, the application manifest (per-monitor DPI, UTF-8, no
// elevation) and the version information into the executable.
fn main() {
    println!("cargo:rerun-if-changed=vibekey.rc");
    println!("cargo:rerun-if-changed=vibekey.manifest");
    println!("cargo:rerun-if-changed=assets/vibekey.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("vibekey.rc", embed_resource::NONE)
            .manifest_required()
            .expect("failed to compile Windows resources (is the Windows SDK installed?)");
    }
}
