use superbean_syntax::{Limits, parse};
fn main() {
    let text="2026-01-01 * \"Example\" \"Purchase\" #test\n  Expenses:Food  12.34 USD\n  Assets:Cash  -12.34 USD\n".repeat(10000);
    let mut times = [0; 11];
    for t in &mut times {
        let start = std::time::Instant::now();
        let result = parse("benchmark", text.as_bytes(), Limits::default());
        *t = start.elapsed().as_micros();
        assert_eq!(result.directives.len(), 10000);
        assert!(result.diagnostics.is_empty());
    }
    times.sort();
    println!(
        "10000 transactions, {} bytes, median {} µs over 11 runs",
        text.len(),
        times[5]
    );
}
