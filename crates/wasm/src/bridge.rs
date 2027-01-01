use std::collections::BTreeMap;
use superbean_plugin::{Body, File, Message, decode, encode, encode_reply};
use wasm_bindgen::prelude::*;

#[path = "../../python/src/operations.rs"]
mod operations;
#[path = "../../python/src/runner_wire.rs"]
mod runner_wire;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = globalThis, js_name = __superbeanDispatch)]
    fn exchange(kind: &str, payload: &str) -> Result<String, JsValue>;
    #[wasm_bindgen(catch, js_namespace = globalThis, js_name = __superbeanFile)]
    fn host_file(packet: &[u8]) -> Result<Vec<u8>, JsValue>;
}

thread_local! {
    static ACTIVE: std::cell::Cell<(u64,u64)> = const { std::cell::Cell::new((0,0)) };
}

fn js_error(error: impl std::fmt::Display) -> JsError {
    JsError::new(&error.to_string())
}

#[wasm_bindgen]
pub fn invoke(frame: &[u8], files_json: &str) -> Result<String, JsError> {
    let mut message = decode(frame).map_err(js_error)?;
    ACTIVE.set((message.load, message.call));
    let Body::Run(request) = &mut message.body else {
        return Err(JsError::new("Expected a Run frame"));
    };
    let files: BTreeMap<String, String> = serde_json::from_str(files_json).map_err(js_error)?;
    request
        .files
        .extend(files.into_iter().map(|(path, source)| File {
            path,
            data: source.into_bytes(),
        }));
    runner_wire::request_json(request).map_err(js_error)
}

#[wasm_bindgen]
pub fn reply(frame: &[u8], result: &str) -> Result<Vec<u8>, JsError> {
    let mut message = decode(frame).map_err(js_error)?;
    let Body::Run(request) = message.body else {
        return Err(JsError::new("Expected a Run frame"));
    };
    message.body = runner_wire::decode_reply(request.state, result).map_err(js_error)?;
    encode_reply(&message).map_err(js_error)
}

#[wasm_bindgen]
pub fn failure(frame: &[u8], reason: &str) -> Result<Vec<u8>, JsError> {
    let mut message = decode(frame).map_err(js_error)?;
    if !matches!(message.body, Body::Run(_)) {
        return Err(JsError::new("Expected a Run frame"));
    }
    message.body = Body::Failure {
        message: reason.into(),
        traceback: String::new(),
    };
    encode_reply(&message).map_err(js_error)
}

#[wasm_bindgen]
pub fn dispatch(request: &str) -> Result<String, JsError> {
    let input = serde_json::from_str(request).map_err(js_error)?;
    let output = operations::dispatch(input, &mut |body| match body {
        Body::Read(_) | Body::List(_) => file_exchange(body),
        Body::Run(request) => {
            let input = runner_wire::request_json(&request).map_err(|error| error.to_string())?;
            let result = worker_exchange("run", &input)?;
            runner_wire::decode_reply(request.state, &result)
        }
        _ => Err("Unexpected bridge operation".into()),
    })
    .map_err(js_error)?;
    Ok(output.to_string())
}

fn file_exchange(body: Body) -> Result<Body, String> {
    let (load, call) = ACTIVE.get();
    let packet = encode(&Message { load, call, body }).map_err(|e| e.to_string())?;
    let bytes = host_file(&packet).map_err(|e| format!("File callback: {e:?}"))?;
    let response = decode(&bytes).map_err(|e| e.to_string())?;
    if (response.load, response.call) != (load, call) {
        return Err("Wrong file reply ID".into());
    }
    Ok(response.body)
}

#[wasm_bindgen]
pub fn file_request(packet: &[u8]) -> Result<String, JsError> {
    match decode(packet).map_err(js_error)?.body {
        Body::Read(path) => super::json(("read", path)),
        Body::List(path) => super::json(("list", path)),
        _ => Err(JsError::new("Expected Read or List")),
    }
}

#[wasm_bindgen]
pub fn file_reply(packet: &[u8], data: Vec<u8>, error: Option<String>) -> Result<Vec<u8>, JsError> {
    let mut message = decode(packet).map_err(js_error)?;
    message.body = match (error, message.body) {
        (Some(reason), _) => Body::FileError(reason),
        (None, Body::Read(_)) => Body::Contents(data),
        (None, Body::List(_)) => Body::Directory(serde_json::from_slice(&data)?),
        _ => return Err(JsError::new("Expected Read or List")),
    };
    encode(&message).map_err(js_error)
}

fn worker_exchange(kind: &str, payload: &str) -> Result<String, String> {
    exchange(kind, payload).map_err(|error| {
        error
            .as_string()
            .unwrap_or_else(|| format!("Worker callback failed: {error:?}"))
    })
}

#[wasm_bindgen]
pub fn module_name(frame: &[u8]) -> Result<String, JsError> {
    let Body::Run(request) = decode(frame).map_err(js_error)?.body else {
        return Err(JsError::new("Expected Run"));
    };
    Ok(request.module)
}
