#![no_main]
use superbean_syntax::*;
use libfuzzer_sys::fuzz_target;
fuzz_target!(|bytes: &[u8]| {
    let Ok(input) = std::str::from_utf8(bytes) else {
        return;
    };
    let text = format_ledger(input, FormatOptions::default());
    let r = parse("fuzz", text.as_bytes(), Limits::default());
    for d in &r.directives {
        if let Ok(output) = print_directive(d, &r.options.dcontext) {
            let parsed = parse("printed", output.as_bytes(), Limits::default());
            assert_eq!(parsed.tree.reconstruct(), output.as_bytes());
        }
    }
});
