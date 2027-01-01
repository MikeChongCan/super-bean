use std::{collections::BTreeSet, sync::Mutex, time::Duration};
use superbean_engine::{Child, Failure, FileData, FileSource, PluginRunner, Request, load};
use superbean_plugin::{Body, Message};

struct Probe<'a> {
    entry: &'a str,
    calls: Mutex<Vec<String>>,
    reply: Mutex<Option<Message>>,
}
impl Probe<'_> {
    fn record(&self, event: &str) {
        self.calls.lock().unwrap().push(event.into());
    }
}
impl FileSource for Probe<'_> {
    fn read(&self, path: &str) -> Result<FileData, String> {
        self.record(path);
        Ok(match path {
            "/main" => self.entry,
            "/part/inc" => "option \"insert_pythonpath\" \"TRUE\"\nplugin \"ignored\"\n",
            _ => unreachable!(),
        }
        .as_bytes()
        .to_vec()
        .into())
    }
    fn list(&self, _: &str) -> Result<Vec<Child>, String> {
        unreachable!()
    }
    fn exists(&self, _: &str) -> Result<bool, String> {
        unreachable!()
    }
}
impl PluginRunner for Probe<'_> {
    fn prestart(&self, _: u64) -> bool {
        self.record("start");
        true
    }
    fn begin_load(&self, paths: &BTreeSet<String>) {
        assert_eq!(paths, &BTreeSet::from(["/part".into()]));
        self.record("paths");
    }
    fn send(&self, mut msg: Message) -> Result<(), String> {
        self.record("run");
        let Body::Run(req) = msg.body else {
            unreachable!()
        };
        msg.body = Body::Success(Box::new(req.state));
        *self.reply.lock().unwrap() = Some(msg);
        Ok(())
    }
    fn poll(&self, _: Duration) -> Result<Option<Message>, String> {
        Ok(self.reply.lock().unwrap().take())
    }
    fn end_load(&self) {
        self.record("end");
    }
}

fn probe(entry: &str, eager: bool, limit: usize, expected: &[&str]) {
    let probe = Probe {
        entry,
        calls: Mutex::default(),
        reply: Mutex::default(),
    };
    let mut request = Request::new("/main", ["/"]);
    request.prestart_python = eager;
    request.max_files = limit;
    let result = load(request, &probe, Some(&probe));
    if limit == 1 {
        assert!(matches!(result, Err(Failure::Limit)));
    } else {
        assert!(result.unwrap().errors().is_empty());
    }
    assert_eq!(probe.calls.into_inner().unwrap(), expected);
}

#[test]
fn safe_7_start_before_includes_but_apply_final_paths_once() {
    let source = "include \"part/inc\"\nplugin \"first\"\nplugin \"second\"\n";
    probe(
        source,
        false,
        2,
        &["/main", "start", "/part/inc", "paths", "run", "run", "end"],
    );
    probe(
        source,
        true,
        2,
        &["start", "/main", "/part/inc", "paths", "run", "run", "end"],
    );
    probe(source, false, 1, &["/main", "start", "end"]);
}

#[test]
fn safe_7_native_and_child_plugins_do_not_start_a_worker_unless_requested() {
    let source =
        "include \"part/inc\"\nplugin \"beancount.plugins.auto\"\nplugin \"beancount.ops.pad\"\n";
    probe(source, false, 2, &["/main", "/part/inc"]);
    probe(source, true, 2, &["start", "/main", "/part/inc", "end"]);
}
