use super::*;
pub(super) fn run(entries: Vec<Directive>, options: &mut Options, config: Option<&str>) -> Output {
    let checks: [Native; 9] = [
        check_commodity::run,
        coherent_cost::run,
        leafonly::run,
        noduplicates::run,
        nounused::run,
        onecommodity::run,
        sellgains::run,
        unique_prices::run,
        check_drained::run,
    ];
    shared::series(entries, options, config, &checks)
}
