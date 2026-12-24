fn main() {
    println!("cargo:rerun-if-changed=assets");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon_with_id("assets/logo.ico", "1")
        .set_manifest_file("assets/program.manifest")
        .set("ProductName", "Tyr Coach Uploader")
        .set("FileDescription", "Tyr Coach Uploader")
        .set("LegalCopyright", "MIT License")
        .compile()
        .expect("the icon and details of the program");
}
