#[path = "../../src/lib.rs"]
mod bindings;
pub use bindings::*;

#[cfg(all(test, feature = "fixtures"))]
mod tests;

#[cfg(feature = "fixtures")]
mod fixtures;

#[cfg(feature = "fixtures")]
use std::{path::Path, sync::Arc};

/// Compare the staged device QA ledgers against their baseline JSON.
#[cfg(feature = "fixtures")]
#[uniffi::export]
pub fn run_fixtures(root: String, runner: Arc<dyn PluginRunner>) -> Result<String, LedgerError> {
    bindings::guard(|| {
        let runner = bindings::Runner::new(runner);
        fixtures::run(Path::new(&root), &runner).map_err(|detail| LedgerError::Data { detail })
    })
}

/// MOBILE-19. Reserve the Python host until the other load has tried to prestart.
#[cfg(feature = "fixtures")]
#[uniffi::export]
pub fn check_mobile_prestart(
    holder: Arc<dyn PluginRunner>,
    runner: Arc<dyn PluginRunner>,
) -> Result<(), LedgerError> {
    struct Source(Option<Arc<dyn PluginRunner>>);
    impl FileSource for Source {
        fn read(&self, _: String) -> Result<FileData, LedgerError> {
            let mut ledger = String::from("2026-01-01 open Assets:Cash\n");
            if let Some(holder) = &self.0 {
                holder.end_load()?;
                ledger.insert_str(0, "plugin \"sample_plugin\"\n");
            }
            Ok(FileData {
                bytes: ledger.into_bytes(),
                modified_ns: 0,
            })
        }
        fn list(&self, _: String) -> Result<Vec<Child>, LedgerError> {
            Ok(Vec::new())
        }
        fn exists(&self, path: String) -> Result<bool, LedgerError> {
            Ok(matches!(path.as_str(), "/ledger" | "/ledger/main.bean"))
        }
    }
    // The first ledger must release a prestarted host even without a Python plugin.
    for busy in [false, true] {
        let loader = Loader::new();
        loader.prestart_python();
        if busy {
            holder.begin_load(Vec::new())?;
        }
        let result = loader.load(
            "/ledger/main.bean".into(),
            vec!["/ledger".into()],
            Arc::new(Source(busy.then(|| holder.clone()))),
            Some(runner.clone()),
        )?;
        if let Some(error) = result.errors(0, u32::MAX)?.first() {
            return Err(LedgerError::Data {
                detail: format!("MOBILE-19: {}", error.message),
            });
        }
    }
    Ok(())
}
