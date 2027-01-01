//! Web and Node bindings.
mod bridge;
mod wire;
use superbean_api as api;
use wasm_bindgen::prelude::*;
use wire::Convert;

fn err(e: api::Error) -> JsError {
    match e {
        api::Error::Query(s) => JsError::new(&s),
        e => JsError::new(&format!("{e:?}")),
    }
}
fn json(data: impl serde::Serialize) -> Result<String, JsError> {
    Ok(serde_json::to_string(&data)?)
}

#[wasm_bindgen]
pub struct Load {
    inner: api::Load,
    snapshot: Option<api::Snapshot>,
    frame: Vec<u8>,
}
#[wasm_bindgen]
impl Load {
    #[wasm_bindgen(constructor)]
    pub fn new(entry: String) -> Self {
        Self {
            inner: api::Load::new(api::Request::new(entry, ["/"])),
            snapshot: None,
            frame: vec![],
        }
    }
    pub fn cancel(&self) {
        self.inner.cancel()
    }
    pub fn step(&mut self) -> Result<String, JsError> {
        use api::Step::*;
        match self.inner.step().map_err(err)? {
            File(id, path) => json(("read", id, path)),
            Directory(id, path) => json(("list", id, path)),
            Exists(id, path) => json(("exists", id, path)),
            Plugin(frame) => {
                self.frame = frame;
                json(("plugin",))
            }
            Done(s) => {
                let n = s.count();
                self.snapshot = Some(s);
                json(("done", n))
            }
        }
    }
    pub fn frame(&self) -> Vec<u8> {
        self.frame.clone()
    }
    pub fn plugin(&mut self, data: &[u8]) -> Result<(), JsError> {
        self.inner.plugin(data).map_err(err)
    }
    pub fn file(
        &mut self,
        id: u32,
        bytes: Vec<u8>,
        modified: &str,
        error: Option<String>,
    ) -> Result<(), JsError> {
        let data = api::FileData {
            bytes,
            modified_ns: modified.parse()?,
        };
        self.inner
            .file(id.into(), error.map_or(Ok(data), Err))
            .map_err(err)
    }
    pub fn directory(&mut self, id: u32, data: &str, error: Option<String>) -> Result<(), JsError> {
        let children: Vec<(String, bool)> = serde_json::from_str(data)?;
        let children = children
            .into_iter()
            .map(|(name, directory)| api::Child { name, directory })
            .collect();
        self.inner
            .directory(id.into(), error.map_or(Ok(children), Err))
            .map_err(err)
    }
    pub fn exists(&mut self, id: u32, value: bool, error: Option<String>) -> Result<(), JsError> {
        self.inner
            .exists(id.into(), error.map_or(Ok(value), Err))
            .map_err(err)
    }
    pub fn page(
        &self,
        method: &str,
        start: usize,
        count: usize,
        date: Option<String>,
        children: bool,
    ) -> Result<String, JsError> {
        let s = self.snapshot()?;
        match method {
            "directives" => json(
                s.directives(start, count)
                    .map_err(err)?
                    .converted::<Vec<wire::Directive>>(),
            ),
            "unresolved" => json(
                s.unresolved(start, count)
                    .converted::<Vec<wire::UnresolvedPosting>>(),
            ),
            "errors" => json(s.errors(start, count).converted::<Vec<wire::Diagnostic>>()),
            "balances" => json(
                s.accounts(date.as_deref(), children, start, count)
                    .map_err(err)?
                    .converted::<Vec<wire::BalanceRow>>(),
            ),
            "prices" => json(s.prices(start, count).converted::<Vec<wire::Price>>()),
            "options" => json(s.options().converted::<wire::Options>()),
            _ => Err(JsError::new("Unknown snapshot request")),
        }
    }
    pub fn query(&self, sql: &str, today: &str, numberify: bool) -> Result<String, JsError> {
        json(
            self.snapshot()?
                .query(sql, today, numberify)
                .map_err(err)?
                .converted::<wire::Table>(),
        )
    }
    pub fn editable(&self, index: u32) -> Result<String, JsError> {
        json(
            self.snapshot()?
                .editable(index.into())
                .map_err(err)?
                .converted::<wire::Draft>(),
        )
    }
    pub fn snapshot_edit(&self, index: u32, operation: &str) -> Result<String, JsError> {
        let op = serde_json::from_str::<wire::Operation>(operation)?;
        json(
            self.snapshot()?
                .edit(index.into(), op.converted())
                .map_err(err)?
                .converted::<wire::Edit>(),
        )
    }
    fn snapshot(&self) -> Result<&api::Snapshot, JsError> {
        self.snapshot
            .as_ref()
            .ok_or_else(|| JsError::new("Load is not complete"))
    }
}
#[wasm_bindgen]
pub fn format(
    text: &str,
    prefix_width: Option<usize>,
    num_width: Option<usize>,
    currency_column: Option<usize>,
) -> String {
    api::format(
        text,
        api::FormatOptions {
            prefix_width,
            num_width,
            currency_column,
        },
    )
}
#[wasm_bindgen]
pub fn edit(text: &str, index: usize, operation: &str) -> Result<String, JsError> {
    let change = match serde_json::from_str::<wire::Operation>(operation)? {
        wire::Operation::Delete => api::Change::Delete,
        wire::Operation::Replace { draft } => {
            api::Change::Replace(api::build(draft.converted()).map_err(err)?)
        }
        wire::Operation::Insert { draft } => {
            api::Change::Insert(api::build(draft.converted()).map_err(err)?)
        }
    };
    json(
        api::edit(text, index, change)
            .map_err(err)?
            .converted::<wire::Edit>(),
    )
}
#[wasm_bindgen]
pub fn apply(text: &str, edit: &str) -> Result<String, JsError> {
    serde_json::from_str::<wire::Edit>(edit)?
        .converted::<api::Edit>()
        .apply(text)
        .map_err(err)
}
