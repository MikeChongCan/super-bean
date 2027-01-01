pub(crate) mod auto;
pub(crate) mod auto_accounts;
mod close_tree;
mod currency_accounts;
mod implicit_prices;
mod pedantic;
mod shared;
pub use auto_accounts::run as auto_accounts;
mod check_average_cost;
mod check_closing;
mod check_commodity;
mod check_drained;
mod coherent_cost;
mod commodity_attr;
mod leafonly;
mod noduplicates;
mod nounused;
mod onecommodity;
mod sellgains;
mod unique_prices;
use std::collections::{BTreeMap, BTreeSet};
use superbean_types::*;

pub type Output = Result<(Vec<Directive>, Vec<Diagnostic>), String>;
pub type Native = fn(Vec<Directive>, &mut Options, Option<&str>) -> Output;
pub trait Plugin {
    fn run(&self, entries: Vec<Directive>, options: &mut Options, config: Option<&str>) -> Output;
}
impl Plugin for Native {
    fn run(&self, entries: Vec<Directive>, options: &mut Options, config: Option<&str>) -> Output {
        self(entries, options, config)
    }
}
pub fn lookup(module: &str) -> Option<Native> {
    match module.strip_prefix("beancount.plugins.")? {
        "auto_accounts" => Some(auto_accounts),
        "check_average_cost" => Some(check_average_cost::run),
        "check_closing" => Some(check_closing::run),
        "check_commodity" => Some(check_commodity::run),
        "check_drained" => Some(check_drained::run),
        "coherent_cost" => Some(coherent_cost::run),
        "commodity_attr" => Some(commodity_attr::run),
        "leafonly" => Some(leafonly::run),
        "noduplicates" => Some(noduplicates::run),
        "nounused" => Some(nounused::run),
        "onecommodity" => Some(onecommodity::run),
        "sellgains" => Some(sellgains::run),
        "unique_prices" => Some(unique_prices::run),
        "auto" => Some(auto::run),
        "close_tree" => Some(close_tree::run),
        "currency_accounts" => Some(currency_accounts::run),
        "implicit_prices" => Some(implicit_prices::run),
        "pedantic" => Some(pedantic::run),
        _ => None,
    }
}

#[derive(Debug)]
pub enum Resolution {
    Native(Native),
    NeedsPython,
    Unknown,
}

/// Resolve before dispatch so the runner can receive the original state and config.
pub fn resolve(module: &str, config: Option<&str>) -> Resolution {
    let Some(plugin) = lookup(module) else {
        return Resolution::Unknown;
    };
    let Some(text) = config else {
        return Resolution::Native(plugin);
    };
    let needs_python = match module {
        "beancount.plugins.check_average_cost" if text.trim().is_empty() => false,
        "beancount.plugins.check_commodity" if text.is_empty() => false,
        "beancount.plugins.commodity_attr"
        | "beancount.plugins.check_average_cost"
        | "beancount.plugins.check_commodity" => shared::parse_config(text).is_err(),
        _ => false,
    };
    if needs_python {
        Resolution::NeedsPython
    } else {
        Resolution::Native(plugin)
    }
}
