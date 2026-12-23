fn main() {
    println!("cargo:rerun-if-changed=assets/rustsnap.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("assets/rustsnap.ico", "1")
        .set_manifest_file("assets/app.manifest")
        .set("ProductName", "RustSnap")
        .set("FileDescription", "RustSnap")
        .set("OriginalFilename", "RustSnap.exe");
    res.compile().expect("compilation des ressources Windows");
}
