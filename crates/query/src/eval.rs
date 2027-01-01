use super::*;
use compile::{Node, Op};
use ledger::Context;
use parser::BinaryOp;
use std::cell::{Cell, RefCell};
pub(super) struct Frame<'a> {
    pub cx: &'a Context<'a>,
    pub columns: &'a [Column],
    pub row: tables::Row<'a>,
    pub sub: Option<&'a [V]>,
    pub balance: Option<&'a RefCell<Inventory>>,
    pub read: Cell<bool>,
    pub aggregates: &'a [V],
}
impl<'a> Frame<'a> {
    pub fn empty(cx: &'a Context<'a>) -> Self {
        Self {
            cx,
            columns: &[],
            row: tables::Row::default(),
            sub: None,
            balance: None,
            read: Cell::new(false),
            aggregates: &[],
        }
    }
}
impl Node {
    pub fn eval(&self, f: &Frame<'_>) -> Result<V> {
        let pos = self.pos;
        let get = |i: usize| self.args[i].eval(f);
        match &self.op {
            Op::Literal(v) => Ok(v.clone()),
            // Sort-only aggregates and nested inputs have no group state during the scan.
            Op::Aggregate(i) => Ok(f.aggregates.get(*i).cloned().unwrap_or(V::Null)),
            Op::Column(i) => {
                if let Some(sub) = f.sub {
                    return Ok(sub[*i].clone());
                }
                let name = &f.columns[*i].name;
                if name == "balance" {
                    // Short-circuited predicates must not advance the inventory.
                    let mut running = f
                        .balance
                        .ok_or_else(|| Error::new("TypeError", pos, "missing balance"))?
                        .borrow_mut();
                    if !f.read.replace(true)
                        && let Some(p) = f.row.posting
                    {
                        running.add_amount(p.units.clone(), p.cost.clone())?;
                    }
                    return Ok(V::Inventory(running.clone()));
                }
                f.row.get(name)
            }
            Op::Unary(op) => scalar::unary(*op, get(0)?, pos),
            Op::Binary(op) => {
                let l = get(0)?;
                if *op == BinaryOp::And && !scalar::truth(&l, pos)? {
                    return Ok(if l == V::Null {
                        V::Null
                    } else {
                        V::Bool(false)
                    });
                }
                if *op == BinaryOp::Or && scalar::truth(&l, pos)? {
                    return Ok(V::Bool(true));
                }
                scalar::binary(*op, l, get(1)?, (&self.args[0].ty, &self.args[1].ty), pos)
            }
            Op::Between => {
                let x = get(0)?;
                let lo = get(1)?;
                let hi = get(2)?;
                if x == V::Null || lo == V::Null || hi == V::Null {
                    return Ok(V::Null);
                }
                let check = |op, x, y, i: usize| {
                    scalar::binary(op, x, y, (&self.args[0].ty, &self.args[i].ty), pos)
                };
                Ok(V::Bool(
                    check(BinaryOp::Ge, x.clone(), lo, 1)?.truth()
                        && check(BinaryOp::Le, x, hi, 2)?.truth(),
                ))
            }
            Op::Attr(key) => tables::attr(get(0)?, key),
            Op::Item => Ok(item(&get(0)?, &get(1)?).unwrap_or(V::Null)),
            Op::Call(name) if name == "coalesce" => {
                for a in &self.args {
                    let v = a.eval(f)?;
                    if v != V::Null {
                        return Ok(v);
                    }
                }
                Ok(V::Null)
            }
            Op::Call(name) => {
                let args = self
                    .args
                    .iter()
                    .map(|a| a.eval(f))
                    .collect::<Result<Vec<_>>>()?;
                f.cx.call(name, &args, pos)
            }
        }
    }
}
fn item(v: &V, key: &V) -> Option<V> {
    let V::Str(k) = key else { return None };
    match v {
        V::OrderedDict(m) => m.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()),
        V::Dict(m) => m.get(k).cloned(),
        V::Entry(e) => item(&tables::entry_meta(e), key),
        _ => None,
    }
}
fn sign(v: &V, absolute: bool) -> Result<V> {
    let num = |n: &Decimal| if absolute { n.abs() } else { n.neg() };
    let amount = |a: &Amount| -> Result<Amount> {
        Ok(Amount {
            number: num(&a.number)?,
            currency: a.currency.clone(),
        })
    };
    let position = |p: &Position| -> Result<Position> {
        Ok(Position {
            units: amount(&p.units)?,
            cost: p.cost.clone(),
        })
    };
    Ok(match v {
        V::Dec(d) => V::Dec(num(d)?),
        V::Amount(a) => V::Amount(amount(a)?),
        V::Position(p) => V::Position(position(p)?),
        V::Inventory(i) => {
            let mut out = Inventory::default();
            for p in i.iter() {
                out.add_position(position(p)?)?;
            }
            V::Inventory(out)
        }
        _ => return Err(Error::new("TypeError", 0, "expected signed value")),
    })
}
fn date_arg(args: &[V]) -> Option<Date> {
    if let Some(V::Date(date)) = args.last() {
        Some(*date)
    } else {
        None
    }
}
impl Context<'_> {
    fn convert(
        &self,
        a: &Amount,
        target: &Currency,
        via: Option<&Currency>,
        date: Option<Date>,
    ) -> Result<Amount> {
        let n = if let Some(rate) = self.ledger.price(&a.currency, target, date) {
            a.number.mul(&rate)?
        } else if let Some(mid) = via
            && let Some(first) = self.ledger.price(&a.currency, mid, date)
            && let Some(second) = self.ledger.price(mid, target, date)
        {
            a.number.mul(&first)?.mul(&second)?
        } else {
            return Ok(a.clone());
        };
        Ok(Amount {
            number: n,
            currency: target.clone(),
        })
    }
    fn reduce(&self, name: &str, p: &Position, args: &[V]) -> Result<Amount> {
        let a = &p.units;
        let quote = p.cost.as_ref().map(|c| &c.currency);
        match (name, p.cost.as_ref(), args) {
            ("convert", _, [_, V::Str(target), ..]) => {
                self.convert(a, &target.as_str().into(), quote, date_arg(args))
            }
            ("value", Some(c), _) => self.convert(a, &c.currency, None, date_arg(args)),
            ("cost", Some(c), _) => Ok(Amount {
                currency: c.currency.clone(),
                number: a.number.mul(&c.number)?,
            }),
            _ => Ok(a.clone()),
        }
    }
    fn call(&self, name: &str, args: &[V], pos: usize) -> Result<V> {
        if let ("getitem", [obj, key, rest @ ..]) = (name, args) {
            return Ok(item(obj, key).unwrap_or_else(|| rest.first().cloned().unwrap_or(V::Null)));
        }
        if let ("any_meta", [key, posting, entry]) = (name, args) {
            return Ok(if posting == &V::Null {
                V::Null
            } else {
                item(posting, key)
                    .or_else(|| item(entry, key))
                    .unwrap_or(V::Null)
            });
        }
        if args.contains(&V::Null) {
            return Ok(V::Null);
        }
        let o = self.options;
        Ok(match (name, args) {
            ("meta" | "entry_meta", [key, obj]) => item(obj, key).unwrap_or(V::Null),
            (
                "open_meta" | "currency_meta" | "commodity_meta" | "open_date" | "close_date",
                [V::Str(key), rest @ ..],
            ) => {
                let map = match name {
                    "open_meta" | "open_date" => &self.opens,
                    "close_date" => &self.closes,
                    _ => &self.commodities,
                };
                let Some(d) = map.get(key.as_str()) else {
                    return Ok(V::Null);
                };
                if name.ends_with("_date") {
                    V::Date(d.date)
                } else {
                    let m = tables::meta(&d.meta, &d.source);
                    if let [key] = rest {
                        item(&m, key).unwrap_or(V::Null)
                    } else {
                        m
                    }
                }
            }
            ("has_account", [V::Str(pattern), V::Set(accounts)]) => {
                let re = scalar::regex(pattern, true, pos)?;
                let mut found = false;
                for account in accounts {
                    if re
                        .is_match(account)
                        .map_err(|e| Error::new(e.kind, pos, e.message))?
                    {
                        found = true;
                        break;
                    }
                }
                V::Bool(found)
            }
            ("account_sortkey", [V::Str(s)]) => {
                let root = s.split(':').next().unwrap_or_default();
                let rank = [
                    &o.name_assets,
                    &o.name_liabilities,
                    &o.name_equity,
                    &o.name_income,
                    &o.name_expenses,
                ]
                .iter()
                .position(|r| r.as_str() == root)
                .ok_or_else(|| Error::new("ValueError", pos, "unknown account root"))?;
                V::Str(format!("{rank}-{s}"))
            }
            ("parent" | "leaf", [V::Str(s)]) if s.is_empty() => V::Null,
            ("parent", [V::Str(s)]) => V::Str(s.rsplit_once(':').map_or("", |x| x.0).into()),
            ("leaf", [V::Str(s)]) => V::Str(s.rsplit(':').next().unwrap_or_default().into()),
            ("root", [V::Str(s), rest @ ..]) => {
                let parts: Vec<_> = s.split(':').collect();
                let count = rest.first().and_then(scalar::clamp_int).unwrap_or(1);
                let len = parts.len() as i64;
                let end = if count < 0 { len + count } else { count }.clamp(0, len);
                V::Str(parts[..end as usize].join(":"))
            }
            ("str" | "repr", [v]) => V::Str(render::string(v, name == "repr")),
            ("number", [V::Amount(a)]) => V::Dec(a.number.clone()),
            ("currency" | "commodity", [V::Amount(a)]) => V::Str(a.currency.to_string()),
            ("getprice", [V::Str(a), V::Str(b), ..]) => self
                .ledger
                .price(&a.as_str().into(), &b.as_str().into(), date_arg(args))
                .map_or(V::Null, V::Dec),
            ("convert", [V::Amount(a), V::Str(b), ..]) => {
                V::Amount(self.convert(a, &b.as_str().into(), None, date_arg(args))?)
            }
            ("abs" | "neg", [v]) => sign(v, name == "abs")?,
            ("possign", [v, V::Str(account)]) => {
                let root = account.split(':').next().unwrap_or_default();
                if root == o.name_assets || root == o.name_expenses {
                    v.clone()
                } else {
                    sign(v, false)?
                }
            }
            ("only", [V::Str(currency), V::Inventory(i)]) => {
                let mut n: Decimal = "0".parse()?;
                for p in i.iter().filter(|p| p.units.currency.as_str() == currency) {
                    n = n.add(&p.units.number)?
                }
                V::Amount(Amount {
                    number: n,
                    currency: currency.as_str().into(),
                })
            }
            ("empty", [V::Inventory(i)]) => V::Bool(i.iter().len() == 0),
            ("filter_currency", [V::Position(p), V::Str(c)]) => {
                if p.units.currency.as_str() == c {
                    args[0].clone()
                } else {
                    V::Null
                }
            }
            ("filter_currency", [V::Inventory(i), V::Str(c)]) => {
                let mut out = Inventory::default();
                for p in i.iter().filter(|p| p.units.currency.as_str() == c) {
                    out.add_position(p.clone())?;
                }
                V::Inventory(out)
            }
            ("units" | "cost" | "convert" | "value", [V::Position(p), ..]) => {
                V::Amount(self.reduce(name, p, args)?)
            }
            ("units" | "cost" | "convert" | "value", [V::Inventory(i), ..]) => {
                let mut out = Inventory::default();
                for p in i.iter() {
                    out.add_amount(self.reduce(name, p, args)?, None)?;
                }
                V::Inventory(out)
            }
            _ => return scalar::call(name, args, self.today, pos),
        })
    }
}
