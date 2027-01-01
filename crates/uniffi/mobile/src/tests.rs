use super::*;
use superbean_plugin::{Body, File, Message, PluginState, Request, decode, encode};
use std::time::{Duration, Instant};

fn start(ms: u64) -> Result<(), String> {
    let home = std::path::PathBuf::from(std::env::var("PYO3_PYTHON").unwrap());
    begin(
        home.parent()
            .unwrap()
            .parent()
            .unwrap()
            .display()
            .to_string(),
        format!("{}/../../python/compat", env!("CARGO_MANIFEST_DIR")),
        String::new(),
        ms,
    )
}
fn launch(code: &str) -> Result<(), String> {
    let msg = Message {
        load: 1,
        call: 2,
        body: Body::Run(Box::new(Request {
            module: "sample".into(),
            config: None,
            files: vec![File {
                path: "sample.py".into(),
                data: code.as_bytes().to_vec(),
            }],
            state: PluginState {
                entries: vec![],
                options: Default::default(),
                diagnostics: vec![],
            },
        })),
    };
    send(&encode(&msg).unwrap())
}

fn run(code: &str) -> Result<Body, String> {
    launch(code)?;
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        if let Some(frame) = poll(20)? {
            let reply = decode(&frame).unwrap();
            assert_eq!((reply.load, reply.call), (1, 2));
            return Ok(reply.body);
        }
    }
    panic!("worker did not respond")
}
#[test]
fn i4_load_isolation_cooperative_timeout_and_permanent_disable() {
    start(2000).unwrap();
    assert!(start(2000).is_err());
    assert!(send(b"wrong version").is_err());
    let good =
        run("import decimal\nassert decimal.getcontext().prec==28\ndecimal.getcontext().prec=6")
            .unwrap();
    assert!(matches!(good, Body::Success(_)), "{good:?}");
    bc_end();
    start(2000).unwrap();
    assert!(
        matches!(run("import decimal\nassert decimal.getcontext().prec==28\nraise ValueError('new module')").unwrap(), Body::Failure{message,..} if message.contains("new module"))
    );
    bc_end();
    // A completed plugin can leave slow import-cache cleanup under load.
    start(2000).unwrap();
    let first = run(r#"
import importlib, time, random
from beancount import _codec
assert not _codec._handles
_codec.encode_value(object())
random.seed(1337)
original = importlib.invalidate_caches
def slow_cleanup():
    importlib.invalidate_caches = original
    time.sleep(0.16)
    original()
importlib.invalidate_caches = slow_cleanup
"#)
    .unwrap();
    assert!(matches!(first, Body::Success(_)), "{first:?}");
    bc_end();
    start(2000).unwrap();
    let next = run(r#"
import random
from beancount import _codec
assert _codec.decode_value({"Opaque": {"handle": 1, "text": "old"}}) == "old"
assert random.random() != random.Random(1337).random()
"#)
    .unwrap();
    assert!(matches!(next, Body::Success(_)), "{next:?}");
    bc_end();
    start(5000).unwrap();
    launch(
        r#"
import importlib, time
original = importlib.invalidate_caches
def slow_cleanup():
    importlib.invalidate_caches = original
    time.sleep(0.16)
    original()
importlib.invalidate_caches = slow_cleanup
while True:
    pass
"#,
    )
    .unwrap();
    assert!(poll(50).unwrap().is_none());
    send(
        &encode(&Message {
            load: 1,
            call: 2,
            body: Body::Cancel,
        })
        .unwrap(),
    )
    .unwrap();
    bc_end();
    start(100).unwrap();
    let t = Instant::now();
    match run("while True:\n    pass") {
        Ok(Body::Failure { message, .. }) | Err(message) => {
            assert!(message.contains("deadline"), "{message}")
        }
        other => panic!("Expected a timeout, got {other:?}"),
    }
    assert!(t.elapsed() >= Duration::from_millis(90));
    bc_end();
    start(100).unwrap();
    let t = Instant::now();
    assert!(
        run("import time\ntime.sleep(1)")
            .unwrap_err()
            .contains("deadline")
    );
    bc_end();
    assert!(t.elapsed() < Duration::from_millis(600));
    assert!(start(100).unwrap_err().contains("restart"));
}
