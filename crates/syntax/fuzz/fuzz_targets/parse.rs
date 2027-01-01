#![no_main]
use superbean_syntax::{Limits, parse};
use libfuzzer_sys::fuzz_target;
fuzz_target!(|bytes: &[u8]| {
    let result = parse("fuzz", bytes, Limits::default());
    assert_eq!(bytes, result.tree.reconstruct());
    for d in result.directives {
        assert!(d.span.start < d.span.end && d.span.end <= bytes.len() as u64);
    }
});
