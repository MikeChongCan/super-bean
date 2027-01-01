use superbean_booking::{Tolerances, check_balance, residual};
use superbean_types::*;
fn cash(n: &str) -> Posting {
    Posting {
        account: "Assets:A".into(),
        units: Amount {
            number: n.parse().unwrap(),
            currency: "USD".into(),
        },
        price: None,
        cost: None,
        meta: None,
        span: None,
        source: None,
        flag: None,
    }
}
#[test]
fn tol_2_boundary_is_inclusive() {
    let tolerances = Tolerances::from([(Currency::from("USD"), "0.05".parse().unwrap())]);
    let mut ps = [cash("1.0"), cash("-1.05")];
    assert!(check_balance(&ps, &tolerances).unwrap());
    ps[1] = cash("-1.051");
    assert!(!check_balance(&ps, &tolerances).unwrap());
    assert!(residual(&ps).unwrap()[&Currency::from("USD")].exact_eq(&"-0.051".parse().unwrap()));
}
