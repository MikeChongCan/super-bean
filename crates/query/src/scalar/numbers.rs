use super::*;
use num_bigint::BigUint;
use num_traits::{Signed, ToPrimitive, Zero};
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};

pub(crate) const MAX_INT_INPUT_DIGITS: usize = 4_300;
const MAX_INT_RESULT_BITS: u64 = 65_536;

pub(crate) fn normalize_int(n: BigInt) -> V {
    n.to_i64().map_or_else(|| V::BigInt(n), V::Int)
}

fn bounded_int(n: BigInt, pos: usize) -> Result<V> {
    if n.bits() > MAX_INT_RESULT_BITS {
        return Err(Error::new(
            "OverflowError",
            pos,
            "integer result exceeds 65536 bits",
        ));
    }
    Ok(normalize_int(n))
}

fn from_i128(n: i128) -> V {
    i64::try_from(n).map_or_else(|_| V::BigInt(n.into()), V::Int)
}

fn big(v: &V) -> Cow<'_, BigInt> {
    match v {
        V::Int(n) => Cow::Owned(BigInt::from(*n)),
        V::BigInt(n) => Cow::Borrowed(n),
        _ => unreachable!("integer operand"),
    }
}

pub(crate) fn clamp_int(v: &V) -> Option<i64> {
    match v {
        V::Int(n) => Some(*n),
        V::BigInt(n) => Some(
            n.to_i64()
                .unwrap_or_else(|| if n.is_negative() { i64::MIN } else { i64::MAX }),
        ),
        _ => None,
    }
}

pub(super) fn decimal(n: i64) -> Decimal {
    n.to_string().parse().expect("i64 is a finite decimal")
}

pub(super) fn as_decimal(v: &V) -> Option<Decimal> {
    match v {
        V::Dec(n) => Some(n.clone()),
        V::Int(n) => Some(decimal(*n)),
        V::BigInt(n) => n.to_string().parse().ok(),
        V::Bool(b) => Some(decimal(i64::from(*b))),
        V::Str(s) => ascii_digits(s, true)?.parse().ok(),
        _ => None,
    }
}

pub(super) fn as_int(v: &V, pos: usize) -> Result<V> {
    Ok(match v {
        V::Int(_) | V::BigInt(_) => v.clone(),
        V::Bool(b) => V::Int(i64::from(*b)),
        V::Dec(n) if n.is_zero() => V::Int(0),
        V::Dec(n) => {
            let (negative, digits, exponent) = n.as_tuple();
            let size = (digits.len() as i32 + exponent).max(0) as usize;
            if size <= 19 {
                let value = (0..size).fold(0_i128, |value, i| {
                    value * 10 + i128::from(digits.get(i).copied().unwrap_or_default())
                });
                from_i128(if negative { -value } else { value })
            } else {
                if size as u64 > MAX_INT_RESULT_BITS / 3 + 1 {
                    return Err(Error::new(
                        "OverflowError",
                        pos,
                        "integer result exceeds 65536 bits",
                    ));
                }
                let sign = if negative { Sign::Minus } else { Sign::Plus };
                let coefficient =
                    BigInt::from_radix_be(sign, &digits[..size.min(digits.len())], 10)
                        .expect("decimal digits");
                let zeroes = size.saturating_sub(digits.len());
                return bounded_int(coefficient * BigInt::from(10u8).pow(zeroes as u32), pos);
            }
        }
        V::Str(s) => {
            let Some(s) = ascii_digits(s.trim(), false) else {
                return Ok(V::Null);
            };
            if s.strip_prefix(['+', '-']).unwrap_or(&s).len() > MAX_INT_INPUT_DIGITS {
                return Ok(V::Null);
            }
            if let Ok(n) = s.parse::<i64>() {
                V::Int(n)
            } else {
                s.parse().map_or(V::Null, normalize_int)
            }
        }
        _ => V::Null,
    })
}

fn ascii_digits(input: &str, decimal: bool) -> Option<String> {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut previous_digit = false;
    while let Some(c) = chars.next() {
        if c == '_' {
            if !decimal && (!previous_digit || chars.peek().and_then(|&c| digit(c)).is_none()) {
                return None;
            }
            previous_digit = false;
        } else if let Some(digit) = digit(c) {
            out.push(digit);
            previous_digit = true;
        } else {
            out.push(c);
            previous_digit = false;
        }
    }
    Some(out)
}

pub(super) fn digit(c: char) -> Option<char> {
    static ND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{Nd}$").expect("valid regex"));
    if c.is_ascii() {
        return c.is_ascii_digit().then_some(c);
    }
    if !ND.is_match(c.encode_utf8(&mut [0; 4])) {
        return None;
    }
    let mut start = u32::from(c);
    while char::from_u32(start - 1).is_some_and(|c| ND.is_match(c.encode_utf8(&mut [0; 4]))) {
        start -= 1;
    }
    Some(char::from(b'0' + ((u32::from(c) - start) % 10) as u8))
}

pub(super) fn result(n: std::result::Result<Decimal, DecimalError>, pos: usize) -> Result<V> {
    n.map(V::Dec).map_err(|e| {
        let kind = match e {
            DecimalError::Overflow => "Overflow",
            DecimalError::DivisionByZero => "DivisionByZero",
            _ => "InvalidOperation",
        };
        Error::new(kind, pos, e.to_string())
    })
}

pub(super) fn int_neg(v: V) -> V {
    match v {
        V::Int(n) => from_i128(-i128::from(n)),
        V::BigInt(n) => normalize_int(-n),
        _ => unreachable!("integer operand"),
    }
}

pub(crate) fn int_op(op: BinaryOp, a: &V, b: &V, pos: usize) -> Result<V> {
    use BinaryOp::*;
    if let (V::Int(a), V::Int(b)) = (a, b) {
        let (a, b) = (i128::from(*a), i128::from(*b));
        let value = match op {
            Add => a + b,
            Subtract => a - b,
            Multiply => a * b,
            Modulo if b == 0 => return Ok(V::Null),
            Modulo => {
                let rem = a % b;
                if rem != 0 && rem.is_negative() != b.is_negative() {
                    rem + b
                } else {
                    rem
                }
            }
            _ => unreachable!("integer arithmetic operator"),
        };
        return Ok(from_i128(value));
    }
    let (a, b) = (big(a), big(b));
    let value = match op {
        Add => a.as_ref() + b.as_ref(),
        Subtract => a.as_ref() - b.as_ref(),
        Multiply => a.as_ref() * b.as_ref(),
        Modulo if b.is_zero() => return Ok(V::Null),
        Modulo => {
            let rem = a.as_ref() % b.as_ref();
            if !rem.is_zero() && rem.sign() != b.sign() {
                rem + b.as_ref()
            } else {
                rem
            }
        }
        _ => unreachable!("integer arithmetic operator"),
    };
    bounded_int(value, pos)
}

pub(crate) fn numeric_order(a: &V, b: &V) -> Option<Ordering> {
    use V::*;
    Some(match (a, b) {
        (Int(a), Int(b)) => a.cmp(b),
        (BigInt(a), BigInt(b)) => a.cmp(b),
        (BigInt(_), Int(_)) | (Int(_), BigInt(_)) => big(a).cmp(&big(b)),
        (Dec(a), Dec(b)) => a.cmp(b),
        (Int(a), Dec(b)) => decimal(*a).cmp(b),
        (Dec(a), Int(b)) => a.cmp(&decimal(*b)),
        (BigInt(a), Dec(b)) => compare_big_decimal(a, b),
        (Dec(a), BigInt(b)) => compare_big_decimal(b, a).reverse(),
        (Bool(a), Bool(b)) => a.cmp(b),
        (Bool(a), _) => return numeric_order(&V::Int(i64::from(*a)), b),
        (_, Bool(b)) => return numeric_order(a, &V::Int(i64::from(*b))),
        _ => return None,
    })
}

fn compare_big_decimal(n: &BigInt, d: &Decimal) -> Ordering {
    let ns = n.sign();
    let ds = if d.is_zero() {
        Sign::NoSign
    } else if d.is_signed() {
        Sign::Minus
    } else {
        Sign::Plus
    };
    if ns != ds || ns == Sign::NoSign {
        let sign_order = |sign| match sign {
            Sign::Minus => -1,
            Sign::NoSign => 0,
            Sign::Plus => 1,
        };
        return sign_order(ns).cmp(&sign_order(ds));
    }
    let n_digits = n.magnitude().to_radix_be(10);
    let (_, d_digits, exp) = d.as_tuple();
    let order = (n_digits.len() as i32)
        .cmp(&(d_digits.len() as i32 + exp))
        .then_with(|| {
            (0..n_digits.len().max(d_digits.len()))
                .map(|i| {
                    n_digits
                        .get(i)
                        .copied()
                        .unwrap_or_default()
                        .cmp(&d_digits.get(i).copied().unwrap_or_default())
                })
                .find(|order| !order.is_eq())
                .unwrap_or(Ordering::Equal)
        });
    if ns == Sign::Minus {
        order.reverse()
    } else {
        order
    }
}

pub(super) fn decimal_op(op: BinaryOp, a: &Decimal, b: &Decimal, pos: usize) -> Result<V> {
    use BinaryOp::*;
    let value = match op {
        Add => a.add(b),
        Subtract => a.sub(b),
        Multiply => a.mul(b),
        Divide | Modulo if b.is_zero() => return Ok(V::Null),
        Divide => a.div(b),
        Modulo => remainder(a, b),
        _ => unreachable!("decimal arithmetic operator"),
    };
    result(value, pos)
}

fn remainder(a: &Decimal, b: &Decimal) -> std::result::Result<Decimal, DecimalError> {
    let scale = a.exponent().min(b.exponent());
    let sign = if a.is_signed() { "-" } else { "" };
    if a.is_zero() {
        return a.add(&format!("{sign}0e{scale}").parse()?);
    }
    if a.precision() + a.exponent() - b.precision() - b.exponent() > 28 {
        return Err(DecimalError::InvalidOperation);
    }
    let scaled = |n: &Decimal| {
        let (_, digits, exponent) = n.as_tuple();
        let coefficient = BigUint::from_radix_be(&digits, 10).expect("decimal digits");
        coefficient * BigUint::from(10u8).pow((exponent - scale) as u32)
    };
    let remainder = if b.exponent() - scale > a.precision() {
        scaled(a)
    } else {
        let (a, b) = (scaled(a), scaled(b));
        if a >= &b * BigUint::from(10u8).pow(28) {
            return Err(DecimalError::InvalidOperation);
        }
        a % b
    };
    let value: Decimal = format!("{sign}{remainder}e{scale}").parse()?;
    value.add(&format!("{sign}0e{scale}").parse()?)
}

pub(super) fn round(value: &V, places: &V, pos: usize) -> Result<V> {
    let nplaces = clamp_int(places).expect("round precision must be an integer");
    match value {
        V::Int(_) | V::BigInt(_) if nplaces >= 0 => Ok(value.clone()),
        V::Int(_) if nplaces < -19 => Ok(V::Int(0)),
        V::Int(n) => {
            let unit = 10_i128.pow((-nplaces) as u32);
            let n = i128::from(*n);
            let quotient = n / unit;
            let remainder = (n % unit).abs();
            let up = remainder * 2 > unit || remainder * 2 == unit && quotient % 2 != 0;
            Ok(from_i128((quotient + i128::from(up) * n.signum()) * unit))
        }
        V::BigInt(n) => {
            let places = nplaces.unsigned_abs();
            if places > n.bits() / 3 + 1 {
                return Ok(V::Int(0));
            }
            let unit = BigInt::from(10u8).pow(places as u32);
            let quotient = n / &unit;
            let remainder = (n % &unit).abs() * 2u8;
            let up = remainder > unit || remainder == unit && !(&quotient % 2u8).is_zero();
            let rounded = if up { quotient + n.signum() } else { quotient };
            bounded_int(rounded * unit, pos)
        }
        V::Dec(_) if matches!(places, V::BigInt(_)) => Err(Error::new(
            "OverflowError",
            pos,
            "Python int too large to convert to C ssize_t",
        )),
        V::Dec(n) => {
            let unit = nplaces
                .checked_neg()
                .and_then(|exponent| format!("1e{exponent}").parse::<Decimal>().ok())
                .ok_or_else(|| Error::new("InvalidOperation", pos, "invalid decimal precision"))?;
            result(n.quantize(&unit), pos)
        }
        _ => Err(Error::new("TypeError", pos, "round requires a number")),
    }
}
