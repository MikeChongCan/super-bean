fn main() {
    // Cargo does not propagate the worker package's rpath to this executable.
    #[cfg(feature = "python")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-env-changed=PYO3_PYTHON");
        let python = std::env::var_os("PYO3_PYTHON").expect("run scripts/python-env first");
        let home = std::path::Path::new(&python)
            .parent()
            .and_then(std::path::Path::parent)
            .expect("expected a Python installation");
        println!(
            "cargo:rustc-link-arg=-Wl,-rpath,{}",
            home.join("lib").display()
        );
    }
}
