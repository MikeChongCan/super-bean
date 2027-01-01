use super::*;
pub(super) fn run(entries: Vec<Directive>, options: &mut Options, config: Option<&str>) -> Output {
    shared::series(
        entries,
        options,
        config,
        &[auto_accounts, implicit_prices::run],
    )
}

pub(crate) fn run_partial(
    entries: Vec<Directive>,
    options: &mut Options,
    config: Option<&str>,
    unresolved: &[superbean_booking::Unresolved],
) -> Output {
    // With a configuration, both functions must report their own LoadError.
    if config.is_some() {
        return run(entries, options, config);
    }
    let (entries, _) = auto_accounts::run_partial(entries, config, unresolved)?;
    shared::series(entries, options, config, &[implicit_prices::run])
}
