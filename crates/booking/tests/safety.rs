use superbean_booking::realization::realize;
use superbean_types::Account;

#[test]
fn safe_3_deep_realization_uses_a_small_stack_for_all_tree_operations() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let left = Account::from(format!("Assets{}", ":A".repeat(20_000)));
            let right = Account::from("Assets:B");
            let tree = realize(&[], [&left, &right]).unwrap();
            let nodes = tree.accounts(false);
            assert_eq!(nodes.len(), 20_003);
            assert_eq!(nodes[20_001].account, left);
            assert_eq!(nodes[20_002].account, right);
            let leaves = tree.accounts(true);
            assert_eq!(leaves[0].account, left);
            assert_eq!(leaves[1].account, right);
            assert_eq!(tree.get(&left).unwrap().account, left);
            assert_eq!(tree.total_balance(false).unwrap().iter().len(), 0);
            assert!(tree.all_postings().is_empty());

            struct Sink;
            impl std::fmt::Write for Sink {
                fn write_str(&mut self, _: &str) -> std::fmt::Result {
                    Ok(())
                }
            }
            use std::fmt::Write as _;
            write!(Sink, "{tree:?}").unwrap();
            let copy = tree.clone();
            assert!(tree == copy);
            drop(copy);
            drop(tree);
        })
        .unwrap()
        .join()
        .unwrap();
}
