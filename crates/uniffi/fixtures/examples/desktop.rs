#[path = "../src/fixtures.rs"]
mod fixtures;

fn main() {
    use beancore_python::Runner;
    use std::{env, path::PathBuf, time::Duration};

    let root = PathBuf::from(env::var_os("BEANCORE_QA_FIXTURES").unwrap());
    let worker = PathBuf::from(env::var_os("BEANCORE_WORKER").unwrap());
    let runner =
        Runner::new(worker, vec![root.join("plugins")], Duration::from_secs(5)).with_seed(1);
    let report = fixtures::run(&root, &runner).unwrap();
    let value: serde_json::Value = serde_json::from_str(&report).unwrap();
    let failures = value["failures"].as_array().unwrap();
    if let Some(path) = env::var_os("BEANCORE_QA_REPORT") {
        std::fs::write(path, &report).unwrap();
    }
    let paths: Vec<_> = failures
        .iter()
        .map(|failure| (&failure["fixture"], &failure["mode"]))
        .collect();
    assert!(paths.is_empty(), "{paths:?}");
}
