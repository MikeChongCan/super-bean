fn main() {
    pyo3_build_config::add_extension_module_link_args();
    let cfg = pyo3_build_config::get();
    assert_eq!(
        cfg.version().to_string(),
        "3.15",
        "Set PYO3_PYTHON to CPython 3.15.3"
    );
    let Some(bin) = cfg.executable() else {
        println!("cargo:rustc-env=BC_PYTHON_HOME=");
        return;
    };
    let bin = std::path::Path::new(bin);
    let home = if cfg!(windows) {
        bin.parent().unwrap()
    } else {
        bin.parent().unwrap().parent().unwrap()
    };
    println!("cargo:rustc-env=BC_PYTHON_HOME={}", home.display());
    // Relocated standalone builds still report /install/lib in sysconfig.
    if std::env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("unix") {
        let lib = home.join("lib");
        println!("cargo:rustc-link-search=native={}", lib.display());
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib.display());
    }
}
