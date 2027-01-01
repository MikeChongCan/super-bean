use super::*;
use crate::parser::{BinaryOp, UnaryOp};
use std::cmp::Ordering;

mod dates;
mod numbers;
mod strings;

pub(crate) use numbers::{MAX_INT_INPUT_DIGITS, clamp_int, normalize_int, numeric_order};
pub(crate) use strings::regex;

pub(crate) fn add_int(a: &V, b: &V, pos: usize) -> Result<V> {
    numbers::int_op(BinaryOp::Add, a, b, pos)
}

pub(crate) fn unary_type(op: UnaryOp, dtype: &str) -> Option<&'static str> {
    match op {
        UnaryOp::Minus => match dtype {
            "int" | "bool" => Some("int"),
            "Decimal" => Some("Decimal"),
            _ => None,
        },
        UnaryOp::Not | UnaryOp::IsNull | UnaryOp::IsNotNull => Some("bool"),
    }
}

fn object_cast(dtype: &str, other: &str) -> Option<&'static str> {
    if dtype != "object" {
        return None;
    }
    match other {
        "int" | "Decimal" => Some("Decimal"),
        "str" => Some("str"),
        "date" => Some("date"),
        _ => None,
    }
}

pub(crate) fn binary_type(op: BinaryOp, left: &str, right: &str) -> Option<&'static str> {
    use BinaryOp::*;
    let l = object_cast(left, right).unwrap_or(left);
    let r = object_cast(right, left).unwrap_or(right);
    let numeric = matches!(l, "int" | "Decimal") && matches!(r, "int" | "Decimal");
    match (op, l, r) {
        (And | Or | In | NotIn, _, _) => Some("bool"),
        (Add, "str", "str") => Some("str"),
        (Add, "date", "int" | "relativedelta") | (Add, "int" | "relativedelta", "date") => {
            Some("date")
        }
        (Subtract, "date", "int" | "relativedelta") => Some("date"),
        (Add, "relativedelta", "relativedelta") => Some("relativedelta"),
        (Subtract, "relativedelta", "date" | "relativedelta") => Some("date"),
        (Subtract, "date", "date") => Some("int"),
        (Add | Subtract | Multiply | Modulo, "int", "int") => Some("int"),
        (Add | Subtract | Multiply | Modulo | Divide, _, _) if numeric => Some("Decimal"),
        (Eq | Ne | Lt | Le | Gt | Ge, _, _) if numeric => Some("bool"),
        (Eq | Ne | Lt | Le | Gt | Ge, "str", "str")
        | (Eq | Ne | Lt | Le | Gt | Ge, "date", "date") => Some("bool"),
        (Regex | NotRegex, "str", "str") => Some("bool"),
        _ => None,
    }
}

fn cast_object(v: V, dtype: Option<&str>) -> V {
    match dtype {
        Some("Decimal") => numbers::as_decimal(&v).map_or(V::Null, V::Dec),
        Some("date") => dates::as_date(&v).map_or(V::Null, V::Date),
        Some("str") if !matches!(v, V::Null) => V::Str(crate::render::string(&v, false)),
        _ => v,
    }
}

pub(crate) fn truth(v: &V, pos: usize) -> Result<bool> {
    if matches!(v, V::Inventory(_)) {
        Err(Error::new(
            "NotImplementedError",
            pos,
            "Use explicit is_empty() method instead.",
        ))
    } else {
        Ok(v.truth())
    }
}

pub(crate) fn unary(op: UnaryOp, v: V, pos: usize) -> Result<V> {
    Ok(match (op, v) {
        (UnaryOp::Not, v) => V::Bool(!truth(&v, pos)?),
        (UnaryOp::IsNull, v) => V::Bool(matches!(v, V::Null)),
        (UnaryOp::IsNotNull, v) => V::Bool(!matches!(v, V::Null)),
        (UnaryOp::Minus, V::Null) => V::Null,
        (UnaryOp::Minus, V::Bool(v)) => V::Int(-i64::from(v)),
        (UnaryOp::Minus, v @ (V::Int(_) | V::BigInt(_))) => numbers::int_neg(v),
        (UnaryOp::Minus, V::Dec(v)) => return numbers::result(v.neg(), pos),
        (UnaryOp::Minus, v) => {
            return Err(Error::new(
                "TypeError",
                pos,
                format!("cannot negate {}", v.ty()),
            ));
        }
    })
}

fn is_null(v: &V) -> bool {
    matches!(v, V::Null)
}

fn logical(op: BinaryOp, left: &V, right: &V, pos: usize) -> Result<V> {
    if op == BinaryOp::And {
        if is_null(left) {
            return Ok(V::Null);
        }
        if !truth(left, pos)? {
            return Ok(V::Bool(false));
        }
        return if is_null(right) {
            Ok(V::Null)
        } else {
            Ok(V::Bool(truth(right, pos)?))
        };
    }
    if truth(left, pos)? || truth(right, pos)? {
        Ok(V::Bool(true))
    } else if is_null(left) || is_null(right) {
        Ok(V::Null)
    } else {
        Ok(V::Bool(false))
    }
}

fn py_eq(a: &V, b: &V, pos: usize) -> Result<bool> {
    if let Some(order) = numeric_order(a, b) {
        return Ok(order.is_eq());
    }
    Ok(match (a, b) {
        (V::Set(a) | V::FrozenSet(a), V::Set(b) | V::FrozenSet(b)) => a == b,
        (V::List(a), V::List(b)) | (V::Tuple(a), V::Tuple(b)) => {
            if a.len() != b.len() {
                return Ok(false);
            }
            for (a, b) in a.iter().zip(b) {
                if !py_eq(a, b, pos)? {
                    return Ok(false);
                }
            }
            true
        }
        (V::Null, V::Null) => true,
        (V::Null, _) | (_, V::Null) => false,
        (V::Amount(_), V::Amount(_)) | (V::Position(_), V::Position(_)) => a == b,
        (V::Amount(a), V::Cost(c)) | (V::Cost(c), V::Amount(a)) => {
            a.number == c.number && a.currency == c.currency
        }
        (V::Position(a), V::Posting(p)) | (V::Posting(p), V::Position(a)) => {
            a.units == p.units && a.cost == p.cost
        }
        (V::Amount(_), other) | (other, V::Amount(_)) => {
            return Err(equality_attribute(other, "number", pos));
        }
        (V::Position(_), other) | (other, V::Position(_)) => {
            return Err(equality_attribute(other, "units", pos));
        }
        _ => a == b,
    })
}

fn equality_attribute(value: &V, field: &str, pos: usize) -> Error {
    let ty = if matches!(value, V::Date(_)) {
        "datetime.date"
    } else {
        value.ty()
    };
    Error::new(
        "AttributeError",
        pos,
        format!("'{ty}' object has no attribute '{field}'"),
    )
}

fn hashable(v: &V, pos: usize) -> Result<()> {
    match v {
        V::Entry(_)
        | V::Posting(_)
        | V::List(_)
        | V::Set(_)
        | V::Dict(_)
        | V::OrderedDict(_)
        | V::Inventory(_) => Err(Error::new(
            "TypeError",
            pos,
            format!("unhashable type: '{}'", v.ty()),
        )),
        V::Tuple(values) => values.iter().try_for_each(|v| hashable(v, pos)),
        _ => Ok(()),
    }
}

fn contains_fields(needle: &V, collection: &V, fields: &[&str], pos: usize) -> Result<bool> {
    for key in fields {
        if py_eq(&tables::attr(collection.clone(), key)?, needle, pos)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn contains(needle: &V, collection: &V, pos: usize) -> Result<bool> {
    Ok(match collection {
        V::Str(s) => {
            if let V::Str(n) = needle {
                s.contains(n)
            } else {
                return Err(Error::new(
                    "TypeError",
                    pos,
                    format!(
                        "'in <string>' requires string as left operand, not {}",
                        needle.ty()
                    ),
                ));
            }
        }
        V::Set(set) | V::FrozenSet(set) => {
            if let V::Str(n) = needle {
                set.contains(n)
            } else {
                if !matches!(needle, V::Set(_)) {
                    hashable(needle, pos)?;
                }
                false
            }
        }
        V::Dict(dict) => {
            hashable(needle, pos)?;
            matches!(needle, V::Str(s) if dict.contains_key(s))
        }
        V::OrderedDict(dict) => {
            hashable(needle, pos)?;
            matches!(needle, V::Str(s) if dict.iter().any(|(key, _)| key == s))
        }
        V::Inventory(inventory) => {
            hashable(needle, pos)?;
            if let V::Tuple(p) = needle
                && let [V::Str(currency), cost] = p.as_slice()
            {
                inventory.iter().any(|p| {
                    p.units.currency.as_str() == currency
                        && match (&p.cost, cost) {
                            (None, V::Null) => true,
                            (Some(a), V::Cost(b)) => a == b,
                            _ => false,
                        }
                })
            } else {
                false
            }
        }
        V::List(values) | V::Tuple(values) => {
            for value in values {
                if py_eq(value, needle, pos)? {
                    return Ok(true);
                }
            }
            false
        }
        V::Amount(_) => return contains_fields(needle, collection, &["number", "currency"], pos),
        V::Cost(_) => {
            return contains_fields(
                needle,
                collection,
                &["number", "currency", "date", "label"],
                pos,
            );
        }
        V::Position(_) => return contains_fields(needle, collection, &["units", "cost"], pos),
        V::Posting(_) => {
            return contains_fields(
                needle,
                collection,
                &["account", "units", "cost", "price", "flag", "meta"],
                pos,
            );
        }
        V::Entry(entry) => {
            let fields: &[&str] = match entry.entry {
                Entry::Open { .. } => &["meta", "date", "account", "currencies", "booking"],
                Entry::Close { .. } => &["meta", "date", "account"],
                Entry::Transaction(_) => &[
                    "meta",
                    "date",
                    "flag",
                    "payee",
                    "narration",
                    "tags",
                    "links",
                ],
                _ => &["meta", "date"],
            };
            return contains_fields(needle, collection, fields, pos);
        }
        _ => {
            return Err(Error::new(
                "TypeError",
                pos,
                format!("argument of type '{}' is not iterable", collection.ty()),
            ));
        }
    })
}

fn compare(op: BinaryOp, a: &V, b: &V, pos: usize) -> Result<V> {
    use BinaryOp::*;
    if matches!(op, Eq | Ne) && matches!((a, b), (V::Interval(..), _) | (_, V::Interval(..))) {
        return Ok(V::Bool((a == b) == (op == Eq)));
    }
    let order = match (a, b) {
        (V::Str(a), V::Str(b)) => a.cmp(b),
        (V::Date(a), V::Date(b)) => a.cmp(b),
        _ => numeric_order(a, b)
            .ok_or_else(|| Error::new("TypeError", pos, "incomparable values"))?,
    };
    Ok(V::Bool(match op {
        Eq => order == Ordering::Equal,
        Ne => order != Ordering::Equal,
        Lt => order == Ordering::Less,
        Le => order != Ordering::Greater,
        Gt => order == Ordering::Greater,
        Ge => order != Ordering::Less,
        _ => unreachable!("comparison operator"),
    }))
}

fn decimal_operand(v: &V, pos: usize) -> Result<Decimal> {
    numbers::as_decimal(v).ok_or_else(|| {
        Error::new(
            "InvalidOperation",
            pos,
            "integer exceeds Decimal construction budget",
        )
    })
}

pub(crate) fn binary(op: BinaryOp, l: V, r: V, types: (&str, &str), pos: usize) -> Result<V> {
    use BinaryOp::*;
    if matches!(op, And | Or) {
        return logical(op, &l, &r, pos);
    }
    let (l, r) = (
        cast_object(
            l,
            object_cast(types.0, types.1).filter(|_| !matches!(op, In | NotIn)),
        ),
        cast_object(
            r,
            object_cast(types.1, types.0).filter(|_| !matches!(op, In | NotIn)),
        ),
    );
    if is_null(&l) || is_null(&r) {
        return Ok(V::Null);
    }
    if matches!(op, Eq | Ne | Lt | Le | Gt | Ge) {
        return compare(op, &l, &r, pos);
    }
    let overflows = || Error::new("OverflowError", pos, "interval outside signed 64-bit range");
    let result = match (op, l, r) {
        (In | NotIn, l, r) => V::Bool(contains(&l, &r, pos)? == (op == In)),
        (Regex | NotRegex, V::Str(hay), V::Str(pattern)) => {
            V::Bool(strings::matches(&hay, &pattern, pos)? == (op == Regex))
        }
        (Add, V::Str(mut a), V::Str(b)) => {
            a.push_str(&b);
            V::Str(a)
        }
        (Add, V::Date(d), V::Int(a)) | (Add, V::Int(a), V::Date(d)) => {
            return dates::shift_date(d, 0, a, pos);
        }
        (Subtract, V::Date(d), V::Int(a)) => {
            return dates::shift_date(d, 0, a.saturating_neg(), pos);
        }
        (Add | Subtract, V::Date(_), V::BigInt(_)) | (Add, V::BigInt(_), V::Date(_)) => {
            return Err(dates::days_overflow(pos));
        }
        (Subtract, V::Date(a), V::Date(b)) => V::Int(
            dates::naive(a)
                .signed_duration_since(dates::naive(b))
                .num_days(),
        ),
        (Add, V::Interval(m, d, w), V::Int(n)) | (Add, V::Int(n), V::Interval(m, d, w)) => {
            return dates::add_days(m, d, w, n, pos);
        }
        (Subtract, V::Date(_), V::Interval(..)) if types.1 == "date" => {
            return Err(dates::missing_attribute(pos));
        }
        (Add, V::Date(d), V::Interval(m, days, _)) | (Add, V::Interval(m, days, _), V::Date(d)) => {
            return dates::shift_date(d, m, days, pos);
        }
        (Subtract, V::Date(d), V::Interval(m, days, _)) => {
            return dates::shift_date(
                d,
                m.checked_neg().ok_or_else(overflows)?,
                days.checked_neg().ok_or_else(overflows)?,
                pos,
            );
        }
        (Add, V::Interval(m, d, w), V::Interval(n, e, z)) => V::Interval(
            m.checked_add(n).ok_or_else(overflows)?,
            d.checked_add(e).ok_or_else(overflows)?,
            w || z,
        ),
        (Subtract, V::Interval(_, d, _), V::Interval(_, e, _)) if types == ("date", "date") => {
            return dates::diff_days(d, e, pos);
        }
        (Subtract, V::Interval(m, d, w), V::Interval(n, e, z)) => V::Interval(
            m.checked_sub(n).ok_or_else(overflows)?,
            d.checked_sub(e).ok_or_else(overflows)?,
            w || z,
        ),
        (
            Add | Subtract | Multiply | Modulo,
            a @ (V::Int(_) | V::BigInt(_)),
            b @ (V::Int(_) | V::BigInt(_)),
        ) => {
            return numbers::int_op(op, &a, &b, pos);
        }
        (
            Add | Subtract | Multiply | Divide | Modulo,
            l @ (V::Int(_) | V::BigInt(_) | V::Dec(_)),
            r @ (V::Int(_) | V::BigInt(_) | V::Dec(_)),
        ) => {
            if matches!(op, Divide | Modulo) && !r.truth() {
                return Ok(V::Null);
            }
            let a = decimal_operand(&l, pos)?;
            let b = decimal_operand(&r, pos)?;
            return numbers::decimal_op(op, &a, &b, pos);
        }
        (op, l, r) => {
            return Err(Error::new(
                "TypeError",
                pos,
                format!("operator {op:?}({}, {}) not supported", l.ty(), r.ty()),
            ));
        }
    };
    Ok(result)
}

pub(crate) fn call(name: &str, args: &[V], today: Date, pos: usize) -> Result<V> {
    if args.iter().any(is_null) {
        return Ok(V::Null);
    }
    Ok(match (name, args) {
        ("bool", [v]) => V::Bool(truth(v, pos)?),
        ("int", [v]) => return numbers::as_int(v, pos),
        ("decimal", [v]) => numbers::as_decimal(v).map_or(V::Null, V::Dec),
        ("round", [v]) => return numbers::round(v, &V::Int(0), pos),
        ("round", [v, places @ (V::Int(_) | V::BigInt(_))]) => {
            return numbers::round(v, places, pos);
        }
        ("safediv", [V::Dec(a), b]) => {
            let b = decimal_operand(b, pos)?;
            if b.is_zero() {
                V::Dec(numbers::decimal(0))
            } else {
                return numbers::result(a.div(&b), pos);
            }
        }
        (
            "today" | "date" | "parse_date" | "date_add" | "date_diff" | "date_part" | "date_trunc"
            | "date_bin" | "day" | "month" | "year" | "yearmonth" | "quarter" | "weekday"
            | "interval",
            _,
        ) => {
            return dates::call(name, args, today, pos);
        }
        _ => return strings::call(name, args, pos),
    })
}
