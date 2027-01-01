use std::time::Instant;
fn main() {
    for n in [10000, 100000] {
        let ledger = format!(
            "2000-01-01 open Assets:A\n2000-01-01 open Equity:E\n{}",
            "2000-01-02 * \"sale\"\n  Assets:A 1.00 USD\n  Equity:E\n".repeat(n)
        );
        let mut times = vec![];
        for _ in 0..20 {
            let start = Instant::now();
            let snapshot = superbean_engine::load_string(&ledger).unwrap();
            times.push(start.elapsed());
            assert_eq!(snapshot.entries().len(), n + 2);
            assert!(snapshot.errors().is_empty());
        }
        times.sort();
        println!("{n} median {:?} p95 {:?}", times[9], times[18]);
    }
}
