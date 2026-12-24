//! Přidá do .exe ikonu a údaje o programu.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("assets/icon.ico")
            .set("ProductName", "ACC Telemetry")
            .set("FileDescription", "ACC Telemetry");
        resource.compile().expect("ikona a údaje o programu");
    }
}
