use spike::*;
use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn exchange(child: &mut Child, data: &[u8]) -> Vec<u8> {
    send(child.stdin.as_mut().unwrap(), data);
    receive(child.stdout.as_mut().unwrap())
}
fn start() -> Child {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    assert_eq!(receive(child.stdout.as_mut().unwrap()), b"ready");
    child
}
fn main() {
    if std::env::args().nth(1).is_some() {
        let home = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("python");
        return serve(home.to_str().unwrap(), std::io::stdin(), std::io::stdout());
    }
    let mut startup = vec![];
    let mut child = loop {
        let t = Instant::now();
        let mut c = start();
        startup.push(t.elapsed().as_micros());
        if startup.len() == 20 {
            break c;
        }
        send(c.stdin.as_mut().unwrap(), b"exit");
        assert!(c.wait().unwrap().success());
    };
    startup.sort();
    println!("startup_p95_us={}", startup[18]);
    println!("{}", check(|data| exchange(&mut child, data)));
    println!(
        "worker_peak_bytes={} host_peak_bytes={}",
        String::from_utf8(exchange(&mut child, b"rss")).unwrap(),
        peak()
    );
    assert_eq!(exchange(&mut child, b"spin"), b"entered");
    std::thread::sleep(Duration::from_millis(150));
    assert!(child.try_wait().unwrap().is_none());
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    let mut fresh = start();
    assert!(exchange(&mut fresh, &records(0)) == records(1));
    send(fresh.stdin.as_mut().unwrap(), b"exit");
    assert!(fresh.wait().unwrap().success());
    println!("kill restart reload=ok");
}
