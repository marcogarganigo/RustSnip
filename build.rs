//! Embeds the Windows resources (application icon and version information)
//! into `rustsnip.exe`, so Explorer, the taskbar and the properties dialog
//! show the RustSnip branding instead of the generic executable icon.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon-16.png");
    println!("cargo:rerun-if-changed=assets/icon-32.png");
    println!("cargo:rerun-if-changed=assets/icon-256.png");

    #[cfg(windows)]
    {
        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "RustSnip");
        res.set("FileDescription", "RustSnip — native screen capture suite for Windows");
        res.set("CompanyName", "Marco Garganigo");
        res.set("LegalCopyright", "Copyright (c) 2026 Marco Garganigo. MIT License.");
        res.set("OriginalFilename", "rustsnip.exe");
        res.set("InternalName", "rustsnip");
        res.set("ProductVersion", &version);
        res.set("FileVersion", &version);
        res.set_language(0x0409);
        if let Err(e) = res.compile() {
            panic!("failed to compile the Windows resources (is the Windows SDK rc.exe available?): {e}");
        }
    }
}
