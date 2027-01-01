#[test]
fn plug_2_auto_accounts_is_native() {
    assert!(superbean_engine::plugins::lookup("beancount.plugins.auto_accounts").is_some());
}
