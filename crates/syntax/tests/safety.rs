use superbean_syntax::{Limits, parse};
use superbean_types::ErrorCode;

#[test]
fn safe_3_oversized_accounts_report_the_source_and_preserve_later_directives() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            for account in [
                format!("Assets{}", ":A".repeat(256)),
                format!("Assets:{}", "É".repeat(2045)),
                format!("Assets{}", ":A".repeat(20_000)),
            ] {
                let input = format!("2000-01-01 open {account}\n2000-01-02 open Assets:Valid\n");
                let result = parse("/limits.bean", input.as_bytes(), Limits::default());
                assert_eq!(result.tree.reconstruct(), input.as_bytes());
                assert_eq!(result.diagnostics.len(), 1);
                let error = &result.diagnostics[0];
                assert_eq!(error.code, ErrorCode::InvalidAccount);
                assert_eq!(error.source.filename.as_ref(), "/limits.bean");
                assert_eq!(error.source.line, 1);
                assert!(error.message.contains("256"));
                assert!(error.message.contains("4096"));
                assert_eq!(result.directives.len(), 1);
                assert_eq!(result.directives[0].source.line, 2);
            }
            let deepest = format!("Assets{}", ":A".repeat(255));
            let longest = format!("Assets:A{}", "É".repeat(2044));
            let input = format!("2000-01-01 open {deepest}\n2000-01-02 open {longest}\n");
            let result = parse("/limits.bean", input.as_bytes(), Limits::default());
            assert!(result.diagnostics.is_empty());
            assert_eq!(result.directives.len(), 2);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn safe_3_arithmetic_nesting_is_bounded_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let limits = Limits {
                depth: usize::MAX,
                ..Limits::default()
            };
            for expr in [
                format!("{}1{}", "(".repeat(20_000), ")".repeat(20_000)),
                format!("{}1", "-".repeat(20_000)),
                format!("{}1", "1+".repeat(20_000)),
            ] {
                let input = format!("2000-01-01 price ABC {expr} USD\n");
                let result = parse("/limits.bean", input.as_bytes(), limits);
                assert_eq!(result.tree.reconstruct(), input.as_bytes());
                if expr.starts_with('(') || expr.starts_with('-') {
                    assert_eq!(result.diagnostics.len(), 1);
                    assert_eq!(result.diagnostics[0].source.line, 1);
                } else {
                    assert!(result.diagnostics.is_empty());
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
