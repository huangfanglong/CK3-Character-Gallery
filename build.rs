//! Puts the icon, the version and the manifest into the program.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/bloodline-index.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/bloodline-index.ico")
        .set_manifest_file("assets/app.manifest")
        .set("ProductName", "CK3 Character Gallery")
        .set("FileDescription", "CK3 Character Gallery")
        .set("CompanyName", "Huang Fang Long")
        .set("LegalCopyright", "© Huang Fang Long. MIT License.");
    if let Err(error) = resource.compile() {
        panic!("The program's icon and version could not be added: {error}");
    }
}
