use std::collections::HashSet;
use superbean_types::{Decimal, DecimalError};
fn d(s: &str) -> Decimal {
    s.parse().unwrap()
}
#[test]
fn d2_python_context() {
    let cases = include_str!("decimal.tsv");
    assert!(cases.lines().count() >= 20_000);
    for line in cases.lines() {
        let v: Vec<_> = line.split('\t').collect();
        let (a, b) = (d(v[0]), d(v[1]));
        assert_eq!(a.to_string(), v[2]);
        assert_eq!(b.to_string(), v[3]);
        assert_eq!((a.cmp(&b) as i8).to_string(), v[4], "{line}");
        let (sign, digits, exponent) = a.as_tuple();
        let digits: String = digits.iter().map(|n| char::from(b'0' + n)).collect();
        assert_eq!(format!("{}:{digits}:{exponent}", u8::from(sign)), v[13]);
        for (i, result) in [
            a.add(&b),
            a.sub(&b),
            a.mul(&b),
            a.div(&b),
            a.neg(),
            a.abs(),
            a.quantize(&b),
            a.normalize(),
        ]
        .into_iter()
        .enumerate()
        {
            let got = result
                .map(|x| x.to_string())
                .unwrap_or_else(|e| format!("{e:?}"));
            assert_eq!(got, v[i + 5], "op {i} {line}");
        }
    }
}
#[test]
fn d2_representation() {
    assert_eq!(d("-0.00").as_tuple(), (true, vec![0], -2));
    assert_eq!(d("-001.230").as_tuple(), (true, vec![1, 2, 3, 0], -3));
    assert!(!d("1.00").exact_eq(&d("1")));
    assert_eq!(
        HashSet::from([d("1"), d("1.0"), d("100e-2"), d("-0"), d("0.0")]).len(),
        2
    );
    for x in [
        "",
        "-",
        ".",
        "1e",
        "e3",
        "1.2.3",
        "NaN",
        "Infinity",
        "1e+-1",
        "1e3000000",
        "1e-99999999999999",
        &"9".repeat(4097),
    ] {
        assert!(x.parse::<Decimal>().is_err(), "{x}")
    }
    assert_eq!(d("1").div(&d("-0")), Err(DecimalError::DivisionByZero));
    let x = d(&"9".repeat(4096));
    assert!(x.div(&x).unwrap().exact_eq(&d("1")));
}
