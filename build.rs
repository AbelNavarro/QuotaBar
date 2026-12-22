fn main() {
    println!("cargo:rerun-if-changed=assets/quotabar.ico");
    println!("cargo:rerun-if-changed=assets/quotabar.manifest");
    println!("cargo:rerun-if-changed=Cargo.toml");
    winres::WindowsResource::new()
        // Windows only allows the taskbar strip (a layered child window) in
        // programs that declare support for Windows 8 or later.
        .set_manifest_file("assets/quotabar.manifest")
        .set_icon("assets/quotabar.ico")
        .set("ProductName", "QuotaBar")
        .set("FileDescription", "QuotaBar usage monitor")
        .set("CompanyName", "Colluvio")
        .compile()
        .expect("compile QuotaBar Windows resources");
    // The GNU linker can discard the resource-only archive (no referenced symbols).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        println!("cargo:rustc-link-arg={}", out.join("resource.o").display());
    }
}
