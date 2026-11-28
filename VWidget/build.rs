use std::path::Path;
use std::process::Command;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && Path::new("app.ico").exists()
        && Path::new("app.rc").exists()
    {
        let out_dir = std::env::var("OUT_DIR").unwrap();
        let res_obj = format!("{}/app_res.o", out_dir);
        let status = Command::new("x86_64-w64-mingw32-windres")
            .args(["app.rc", "-O", "coff", "-o", &res_obj])
            .status()
            .expect("Cần cài gcc-mingw-w64-x86-64");
        assert!(status.success());
        println!("cargo:rustc-link-arg={}", res_obj);
        println!("cargo:rerun-if-changed=app.rc");
        println!("cargo:rerun-if-changed=app.ico");
    }
}