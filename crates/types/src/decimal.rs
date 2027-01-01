use num_bigint::BigUint;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
    str::FromStr,
    sync::Arc,
};

const PREC: i32 = 28;
const TINY: i32 = -1_000_026;
const MAX: i32 = 999_999;

/// Errors from exact input or the default decimal context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecimalError {
    /// Not a finite decimal literal.
    Syntax,
    /// Input length or exponent exceeds the construction budget.
    Limit,
    /// Nonzero number divided by zero.
    DivisionByZero,
    /// Undefined quotient or invalid quantization.
    InvalidOperation,
    /// Rounded adjusted exponent exceeds 999999.
    Overflow,
}
impl fmt::Display for DecimalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for DecimalError {}
type Result<T> = std::result::Result<T, DecimalError>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Coeff {
    Small(u128),
    Large(Arc<BigUint>),
}
impl Coeff {
    fn digits(&self) -> String {
        match self {
            Self::Small(n) => n.to_string(),
            Self::Large(n) => n.to_string(),
        }
    }
    fn big(&self) -> BigUint {
        match self {
            Self::Small(n) => (*n).into(),
            Self::Large(n) => (**n).clone(),
        }
    }
    fn len(&self) -> i32 {
        match self {
            Self::Small(n) => n.checked_ilog10().unwrap_or(0) as i32 + 1,
            Self::Large(n) => n.to_string().len() as i32,
        }
    }
}
/// A finite decimal. Parsing is exact (4096 digits, 8192 bytes, stored
/// exponent ±2000000). Arithmetic uses 28 significant digits, half-even.
/// Equality, ordering and hashing compare numeric values. Wire form is text.
#[derive(Clone, Debug)]
pub struct Decimal {
    negative: bool,
    coeff: Coeff,
    exp: i32,
}
impl FromStr for Decimal {
    type Err = DecimalError;
    fn from_str(s: &str) -> Result<Self> {
        use DecimalError::*;
        if s.len() > 8192 {
            return Err(Limit);
        }
        let s = s.trim();
        let negative = s.starts_with('-');
        let unsigned = s.strip_prefix(['-', '+']).unwrap_or(s);
        let (base, exp) = if let Some((b, e)) = unsigned.split_once(['e', 'E']) {
            let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
            if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return Err(Syntax);
            }
            (b, e.parse::<i32>().map_err(|_| Limit)?)
        } else {
            (unsigned, 0)
        };
        let (whole, frac) = base.split_once('.').unwrap_or((base, ""));
        if whole.len() + frac.len() > 4096 {
            return Err(Limit);
        }
        if whole.is_empty() && frac.is_empty()
            || !whole
                .bytes()
                .chain(frac.bytes())
                .all(|c| c.is_ascii_digit())
        {
            return Err(Syntax);
        }
        let exp = exp
            .checked_sub(frac.len() as i32)
            .filter(|e| (-2_000_000..=2_000_000).contains(e))
            .ok_or(Limit)?;
        let digits = format!("{whole}{frac}");
        let coeff = match digits.parse::<u128>() {
            Ok(n) => Coeff::Small(n),
            Err(_) => Coeff::Large(Arc::new(digits.parse().map_err(|_| Syntax)?)),
        };
        Ok(Self {
            negative,
            coeff,
            exp,
        })
    }
}
impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negative {
            f.write_str("-")?
        }
        let s = self.coeff.digits();
        let point = s.len() as i32 + self.exp;
        if self.exp > 0 || point < -5 {
            f.write_str(&s[..1])?;
            if s.len() > 1 {
                write!(f, ".{}", &s[1..])?
            }
            write!(f, "E{:+}", point - 1)
        } else if self.exp == 0 {
            f.write_str(&s)
        } else if point <= 0 {
            write!(f, "0.{}{s}", "0".repeat((-point) as usize))
        } else {
            let (a, b) = s.split_at(point as usize);
            write!(f, "{a}.{b}")
        }
    }
}
impl Serialize for Decimal {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for Decimal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Text;
        impl serde::de::Visitor<'_> for Text {
            type Value = Decimal;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a decimal string")
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> std::result::Result<Decimal, E> {
                text.parse().map_err(E::custom)
            }
        }
        d.deserialize_str(Text)
    }
}

impl Decimal {
    fn small(negative: bool, n: u128, exp: i32) -> Self {
        Self {
            negative,
            coeff: Coeff::Small(n),
            exp,
        }
    }
    /// Exact sign bit, base-ten digits and exponent, including signed zero.
    pub fn as_tuple(&self) -> (bool, Vec<u8>, i32) {
        (
            self.negative,
            self.coeff.digits().bytes().map(|c| c - b'0').collect(),
            self.exp,
        )
    }
    /// Stored exponent, including insignificant places.
    pub fn exponent(&self) -> i32 {
        self.exp
    }
    /// One unit at the last stored decimal place.
    pub fn quantum(&self) -> Self {
        Self::small(false, 1, self.exp)
    }
    /// True for negative numbers and negative zero.
    pub fn is_signed(&self) -> bool {
        self.negative
    }
    /// True for either sign of zero.
    pub fn is_zero(&self) -> bool {
        self.coeff == Coeff::Small(0)
    }
    /// Number of significant digits including trailing zeros.
    pub fn precision(&self) -> i32 {
        self.coeff.len()
    }
    /// Compare all representation fields.
    pub fn exact_eq(&self, b: &Self) -> bool {
        self.negative == b.negative && self.exp == b.exp && self.coeff == b.coeff
    }
    fn adjusted(&self) -> i32 {
        self.exp + self.precision() - 1
    }
    fn magnitude(&self, b: &Self) -> Ordering {
        match (self.is_zero(), b.is_zero()) {
            (false, false) => self.adjusted().cmp(&b.adjusted()).then_with(|| {
                self.coeff
                    .digits()
                    .trim_end_matches('0')
                    .cmp(b.coeff.digits().trim_end_matches('0'))
            }),
            (a, b) => b.cmp(&a),
        }
    }
    // Round the discarded suffix once. Sticky means division had a nonzero remainder.
    fn cut(s: &str, drop: i32, sticky: bool) -> u128 {
        if drop > s.len() as i32 {
            return 0;
        }
        let (keep, tail) = s.split_at(s.len() - drop as usize);
        let n = if keep.is_empty() {
            0
        } else {
            keep.parse::<u128>().expect("at most 28 digits")
        };
        let up = match tail.as_bytes().split_first() {
            Some((&b'5', rest)) => sticky || n % 2 == 1 || rest.iter().any(|&x| x != b'0'),
            Some((&x, _)) => x > b'5',
            None => false,
        };
        n + u128::from(up)
    }
    fn rounded(neg: bool, s: &str, exp: i32, sticky: bool) -> Result<Self> {
        if s == "0" {
            return Ok(Self::small(neg, 0, exp.clamp(TINY, MAX)));
        }
        let drop = (s.len() as i32 - PREC).max(TINY - exp).max(0);
        let mut n = Self::cut(s, drop, sticky);
        let mut e = exp + drop;
        if n == 10u128.pow(28) {
            n /= 10;
            e += 1
        }
        let out = Self::small(neg, n, e);
        if out.adjusted() > MAX {
            Err(DecimalError::Overflow)
        } else {
            Ok(out)
        }
    }
    fn context(neg: bool, n: u128, e: i32) -> Result<Self> {
        if n < 10u128.pow(28) && (TINY..=MAX - 27).contains(&e) {
            Ok(Self::small(neg, n, e))
        } else {
            Self::rounded(neg, &n.to_string(), e, false)
        }
    }
    fn sum(&self, b: &Self, subtract: bool) -> Result<Self> {
        let (a, b, sa, sb) = if self.exp >= b.exp {
            (self, b, self.negative, b.negative ^ subtract)
        } else {
            (b, self, b.negative ^ subtract, self.negative)
        };
        let gap = (a.exp - b.exp) as u32;
        if a.is_zero() {
            return Self::rounded(sb && (!b.is_zero() || sa), &b.coeff.digits(), b.exp, false);
        }
        if let (Coeff::Small(x), Coeff::Small(y)) = (&a.coeff, &b.coeff)
            && let Some(x) = 10u128.checked_pow(gap).and_then(|p| x.checked_mul(p))
        {
            if sa != sb {
                return Self::context(
                    if x > *y { sa } else { sb && x != *y },
                    x.abs_diff(*y),
                    b.exp,
                );
            }
            if let Some(n) = x.checked_add(*y) {
                return Self::context(sa, n, b.exp);
            }
        }
        // Beyond the guard digits only the direction of the perturbation matters.
        let (shift, y) = if gap as i32 > b.precision() + PREC + 1 {
            (30, BigUint::from(u8::from(!b.is_zero())))
        } else {
            (gap, b.coeff.big())
        };
        let x = a.coeff.big() * power(shift);
        let (neg, n) = if sa == sb {
            (sa, x + y)
        } else if x >= y {
            (sa && x != y, x - y)
        } else {
            (sb, y - x)
        };
        Self::rounded(neg, &n.to_string(), a.exp - shift as i32, false)
    }
    /// Context addition.
    pub fn add(&self, b: &Self) -> Result<Self> {
        self.sum(b, false)
    }
    /// Context subtraction without rounding either operand first.
    pub fn sub(&self, b: &Self) -> Result<Self> {
        self.sum(b, true)
    }
    /// Context multiplication.
    pub fn mul(&self, b: &Self) -> Result<Self> {
        let neg = self.negative ^ b.negative;
        let exp = self.exp + b.exp;
        if let (Coeff::Small(a), Coeff::Small(b)) = (&self.coeff, &b.coeff)
            && let Some(n) = a.checked_mul(*b)
        {
            return Self::context(neg, n, exp);
        }
        Self::rounded(
            neg,
            &(self.coeff.big() * b.coeff.big()).to_string(),
            exp,
            false,
        )
    }
    /// Context division. Exact quotients preserve the preferred exponent where possible.
    pub fn div(&self, b: &Self) -> Result<Self> {
        if b.is_zero() {
            return Err(if self.is_zero() {
                DecimalError::InvalidOperation
            } else {
                DecimalError::DivisionByZero
            });
        }
        let neg = self.negative ^ b.negative;
        let exp = self.exp - b.exp;
        if self.is_zero() {
            return Self::context(neg, 0, exp);
        }
        let scale = (PREC + 1 + b.precision() - self.precision()).max(0) as u32;
        let (mut digits, sticky) = if let (Coeff::Small(a), Coeff::Small(b)) =
            (&self.coeff, &b.coeff)
            && let Some(n) = 10u128.checked_pow(scale).and_then(|p| a.checked_mul(p))
        {
            ((n / b).to_string(), n % b != 0)
        } else {
            let n = self.coeff.big() * power(scale);
            let den = b.coeff.big();
            let q = &n / &den;
            let rem = &q * den != n;
            (q.to_string(), rem)
        };
        let mut e = exp - scale as i32;
        if !sticky {
            while e < exp && digits.ends_with('0') {
                digits.pop();
                e += 1
            }
        }
        Self::rounded(neg, &digits, e, sticky)
    }
    /// Context negation. Exact zero becomes positive.
    pub fn neg(&self) -> Result<Self> {
        Self::rounded(
            !self.negative && !self.is_zero(),
            &self.coeff.digits(),
            self.exp,
            false,
        )
    }
    /// Context absolute value.
    pub fn abs(&self) -> Result<Self> {
        Self::rounded(false, &self.coeff.digits(), self.exp, false)
    }
    /// Round to the other operand's exponent, which must fit the context.
    pub fn quantize(&self, b: &Self) -> Result<Self> {
        let e = b.exp;
        if !(TINY..=MAX).contains(&e) || !self.is_zero() && self.adjusted() - e >= PREC {
            return Err(DecimalError::InvalidOperation);
        }
        if self.is_zero() {
            return Ok(Self::small(self.negative, 0, e));
        }
        let s = self.coeff.digits();
        let n = if e >= self.exp {
            Self::cut(&s, e - self.exp, false)
        } else {
            Self::cut(&s, 0, false) * 10u128.pow((self.exp - e) as u32)
        };
        let out = Self::small(self.negative, n, e);
        if out.precision() > PREC || out.adjusted() > MAX {
            Err(DecimalError::InvalidOperation)
        } else {
            Ok(out)
        }
    }
    /// Apply the context then remove trailing zeros. Zero keeps its sign.
    pub fn normalize(&self) -> Result<Self> {
        let mut out = Self::rounded(self.negative, &self.coeff.digits(), self.exp, false)?;
        if out.is_zero() {
            out.exp = 0
        } else if let Coeff::Small(n) = &mut out.coeff {
            while *n % 10 == 0 {
                *n /= 10;
                out.exp += 1
            }
        }
        Ok(out)
    }
}
fn power(n: u32) -> BigUint {
    BigUint::from(10u8).pow(n)
}
impl Ord for Decimal {
    fn cmp(&self, b: &Self) -> Ordering {
        match (self.negative && !self.is_zero(), b.negative && !b.is_zero()) {
            (true, true) => b.magnitude(self),
            (false, false) => self.magnitude(b),
            (a, b) => b.cmp(&a),
        }
    }
}
impl PartialOrd for Decimal {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
impl PartialEq for Decimal {
    fn eq(&self, b: &Self) -> bool {
        self.cmp(b) == Ordering::Equal
    }
}
impl Eq for Decimal {}
impl Hash for Decimal {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.is_zero().hash(h);
        if !self.is_zero() {
            self.negative.hash(h);
            self.adjusted().hash(h);
            self.coeff.digits().trim_end_matches('0').hash(h)
        }
    }
}
