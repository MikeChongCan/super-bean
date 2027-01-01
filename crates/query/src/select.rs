use super::*;
use compile::{Aggregate, Compiler, Node, invalid};
use eval::Frame;
use ledger::Context;
use parser::{Expr, ExprKind, Select, Source};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
};

impl Hash for V {
    fn hash<H: Hasher>(&self, h: &mut H) {
        std::mem::discriminant(self).hash(h);
        match self {
            V::Str(s) => s.hash(h),
            V::Int(i) => i.hash(h),
            V::BigInt(i) => i.hash(h),
            V::Dec(d) => d.hash(h),
            V::Date(d) => d.hash(h),
            V::Bool(b) => b.hash(h),
            V::Interval(m, d, monday) => (m, d, monday).hash(h),
            V::Set(s) | V::FrozenSet(s) => s.hash(h),
            V::Tuple(l) | V::List(l) => l.hash(h),
            V::Dict(m) => m.hash(h),
            V::OrderedDict(m) => m.hash(h),
            V::Position(p) => {
                p.units.hash(h);
                p.cost.hash(h)
            }
            V::Amount(a) => a.hash(h),
            V::Cost(c) => c.hash(h),
            V::Inventory(i) => {
                for p in i.iter() {
                    p.units.hash(h);
                    p.cost.hash(h)
                }
            }
            V::Entry(d) => (&d.source.filename, d.source.line).hash(h),
            V::Posting(p) => p.account.hash(h),
            V::Null | V::Booking(_) => {}
        }
    }
}
fn order_class(v: &V) -> &'static str {
    match v {
        V::Bool(_) | V::Int(_) | V::BigInt(_) | V::Dec(_) => "number",
        V::Set(_) | V::FrozenSet(_) => "set",
        _ => v.ty(),
    }
}

fn unordered_cost(a: &Cost, b: &Cost) -> bool {
    a.number == b.number
        && a.currency == b.currency
        && (a.date.is_some() != b.date.is_some()
            || a.date == b.date && a.label.is_some() != b.label.is_some())
}

fn cost_key(c: &Cost) -> (&Decimal, &Currency, Option<Date>, Option<&str>) {
    (&c.number, &c.currency, c.date, c.label.as_deref())
}

fn unordered(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Null, _) | (_, V::Null) => false,
        (V::OrderedDict(_) | V::Dict(_) | V::Interval(..) | V::Booking(_), _) => true,
        (V::Entry(x), V::Entry(y)) => x.source != y.source || x.meta != y.meta,
        (V::Cost(x), V::Cost(y)) => unordered_cost(x, y),
        _ => order_class(a) != order_class(b),
    }
}

// Even a failed comparison must preserve the sort's total order.
fn sort_key(a: &V, b: &V, invalid: &mut bool) -> Ordering {
    *invalid |= unordered(a, b);
    compare(a, b)
}

fn less(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Set(x) | V::FrozenSet(x), V::Set(y) | V::FrozenSet(y)) => {
            x.len() < y.len() && x.is_subset(y)
        }
        _ => compare(a, b).is_lt(),
    }
}

fn greater(a: &V, b: &V, pos: usize) -> Result<bool> {
    // Amount and Position implement < for sorting but inherit tuple > for max.
    let amount_key =
        |x: &Amount, y: &Amount| (&x.number, &x.currency).cmp(&(&y.number, &y.currency));
    Ok(match (a, b) {
        (V::Amount(x), V::Amount(y)) => amount_key(x, y).is_gt(),
        (V::Position(x), V::Position(y)) => match amount_key(&x.units, &y.units) {
            Ordering::Equal => match (&x.cost, &y.cost) {
                (None, None) => false,
                (Some(a), Some(b)) if !unordered_cost(a, b) => cost_key(a) > cost_key(b),
                _ => return Err(Error::new("TypeError", pos, "incomparable costs")),
            },
            other => other.is_gt(),
        },
        _ => less(b, a),
    })
}
fn compare(a: &V, b: &V) -> Ordering {
    match (a, b) {
        (V::Null, V::Null) => Ordering::Equal,
        (V::Null, _) => Ordering::Less,
        (_, V::Null) => Ordering::Greater,
        (V::Str(x), V::Str(y)) => x.cmp(y),
        (V::Date(x), V::Date(y)) => x.cmp(y),
        (V::Amount(x), V::Amount(y)) => x.currency.cmp(&y.currency).then(x.number.cmp(&y.number)),
        (V::Position(x), V::Position(y)) => render::position_order(x, y),
        (V::List(x), V::List(y)) | (V::Tuple(x), V::Tuple(y)) => x
            .iter()
            .zip(y)
            .map(|(x, y)| compare(x, y))
            .find(|c| !c.is_eq())
            .unwrap_or_else(|| x.len().cmp(&y.len())),
        (V::Inventory(x), V::Inventory(y)) => {
            let mut a = x.iter().collect::<Vec<_>>();
            let mut b = y.iter().collect::<Vec<_>>();
            for v in [&mut a, &mut b] {
                v.sort_by(|x, y| render::position_order(x, y))
            }
            a.iter()
                .zip(&b)
                .map(|(x, y)| render::position_order(x, y))
                .find(|c| !c.is_eq())
                .unwrap_or_else(|| a.len().cmp(&b.len()))
        }
        (V::Set(x) | V::FrozenSet(x), V::Set(y) | V::FrozenSet(y)) => {
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        }
        (V::Cost(x), V::Cost(y)) => cost_key(x).cmp(&cost_key(y)),
        _ => order_class(a).cmp(order_class(b)).then_with(|| {
            scalar::numeric_order(a, b)
                .unwrap_or_else(|| render::string(a, false).cmp(&render::string(b, false)))
        }),
    }
}
impl Aggregate {
    fn initial(&self) -> V {
        match (self.name.as_str(), self.ty.as_str()) {
            ("count", _) | ("sum", "int" | "bool") => V::Int(0),
            ("sum", "Decimal") => V::Dec("0".parse().expect("zero")),
            ("sum", _) => V::Inventory(Inventory::default()),
            _ => V::Null,
        }
    }
    fn update(&self, state: &mut V, frame: &Frame<'_>) -> Result<()> {
        let v = self.arg.eval(frame)?;
        if v == V::Null && self.name != "last" {
            return Ok(());
        }
        match (self.name.as_str(), state, v) {
            ("count", V::Int(n), _) => *n += 1,
            ("sum", old @ (V::Int(_) | V::BigInt(_)), new @ (V::Int(_) | V::BigInt(_))) => {
                *old = scalar::add_int(old, &new, self.arg.pos)?;
            }
            ("sum", old @ (V::Int(_) | V::BigInt(_)), V::Bool(x)) => {
                *old = scalar::add_int(old, &V::Int(i64::from(x)), self.arg.pos)?;
            }
            ("sum", V::Dec(n), V::Dec(x)) => *n = n.add(&x)?,
            ("sum", V::Inventory(i), V::Amount(a)) => {
                i.add_amount(a, None)?;
            }
            ("sum", V::Inventory(i), V::Position(p)) => {
                i.add_position(p)?;
            }
            ("sum", V::Inventory(i), V::Inventory(other)) => {
                for p in other.iter() {
                    i.add_position(p.clone())?;
                }
            }
            ("sum", _, _) => return Err(Error::new("TypeError", self.arg.pos, "invalid summand")),
            (op, old, v) => {
                if matches!(op, "min" | "max") && unordered(&v, old) {
                    return Err(Error::new(
                        "TypeError",
                        self.arg.pos,
                        "unordered aggregate input",
                    ));
                }
                if *old == V::Null
                    || op == "last"
                    || op == "min" && less(&v, old)
                    || op == "max" && greater(&v, old, self.arg.pos)?
                {
                    *old = v
                }
            }
        }
        Ok(())
    }
}
fn reference(expr: &Expr, columns: &[Column]) -> Result<Option<usize>> {
    match &expr.kind {
        ExprKind::Index(n) => n
            .checked_sub(1)
            .filter(|&i| i < columns.len())
            .map(Some)
            .ok_or_else(|| invalid(expr.pos, "column index out of bounds")),
        ExprKind::Column(name) | ExprKind::Quoted(name) => {
            Ok(columns.iter().position(|c| &c.name == name))
        }
        _ => Ok(None),
    }
}
fn predicate(n: &Node, f: &Frame<'_>) -> Result<bool> {
    scalar::truth(&n.eval(f)?, n.pos)
}
struct Group {
    key: Vec<V>,
    states: Vec<V>,
}
impl Context<'_> {
    pub fn select(&self, s: &Select, default: &str) -> Result<Output> {
        self.compile_select(s, default, true)
    }

    pub(super) fn compile_select(
        &self,
        s: &Select,
        default: &str,
        execute: bool,
    ) -> Result<Output> {
        let period = Period {
            open: s.summary.open,
            close: s.summary.close,
            close_at_end: s.summary.close_at_end,
            clear: s.summary.clear,
        };
        if let (Some(a), Some(b)) = (period.open, period.close)
            && b < a
        {
            return Err(invalid(s.pos, "close before open"));
        }
        let mut sub = None;
        let table = match &s.from {
            Some(Source::Table { name, pos }) => {
                if name == "print" || tables::schema(name).is_none() {
                    return Err(invalid(*pos, format!("unknown table {name}")));
                }
                name.as_str()
            }
            Some(Source::Subquery(q)) => {
                sub = Some(self.compile_select(q, default, execute)?.into_table());
                "subquery"
            }
            Some(Source::Print) => "print",
            None => default,
        };
        let mut schema = if let Some(data) = &sub {
            data.columns.clone()
        } else {
            tables::schema(table).ok_or_else(|| invalid(s.pos, "unknown table"))?
        };
        if table == "print" {
            schema[0].name = "entry".into();
            schema.extend(tables::schema("entries").expect("entries"))
        }
        let mut compiler = Compiler {
            cx: self,
            columns: &schema,
            table,
            aggregates: vec![],
            projection: true,
        };
        let mut targets = vec![];
        let mut columns = vec![];
        for target in &s.targets {
            if matches!(target.expr.kind, ExprKind::Star) {
                let names = if sub.is_some() {
                    schema.iter().map(|c| c.name.clone()).collect()
                } else {
                    tables::wildcard(table)
                };
                for name in names {
                    let expr = Expr::new(ExprKind::Column(name.clone()), target.expr.pos);
                    let node = compiler.compile(&expr)?;
                    columns.push(Column {
                        name,
                        datatype: node.ty.clone(),
                    });
                    targets.push(node)
                }
            } else {
                let n = compiler.compile(&target.expr)?;
                columns.push(Column {
                    name: target.alias.clone().unwrap_or_else(|| target.expr.name()),
                    datatype: n.ty.clone(),
                });
                targets.push(n)
            }
        }
        compiler.projection = false;
        let visible = targets.len();
        let mut filters = vec![];
        for e in s.summary.filter.iter().chain(s.filter.iter()) {
            let n = compiler.compile(e)?;
            if n.aggregate {
                return Err(invalid(e.pos, "aggregate in filter"));
            }
            filters.push(n);
        }
        let mut keys = vec![];
        let grouped = !s.group_by.is_empty() || targets.iter().any(|n| n.aggregate);
        if s.group_by.is_empty() && grouped {
            keys.extend((0..visible).filter(|&i| !targets[i].aggregate))
        }
        for expr in &s.group_by {
            let i = resolve(expr, &columns, &mut targets, &mut compiler)?;
            let node = &targets[i];
            if node.aggregate {
                return Err(invalid(expr.pos, "aggregate in GROUP BY"));
            }
            match node.ty.as_str() {
                "dict" | "set" | "list" | "Inventory" | "Metadata" => {
                    return Err(invalid(expr.pos, "unhashable group"));
                }
                "Set" => return Err(Error::new("TypeError", expr.pos, "invalid group type")),
                _ => {}
            }
            keys.push(i);
        }
        let having = s.having.as_ref().map(|e| compiler.compile(e)).transpose()?;
        if let Some(h) = &having
            && !h.aggregate
        {
            return Err(invalid(h.pos, "HAVING requires aggregate"));
        }
        let mut order = vec![];
        for item in &s.order_by {
            let i = resolve(&item.expr, &columns, &mut targets, &mut compiler)?;
            order.push((i, item.descending));
        }
        let mut key_index = vec![None; targets.len()];
        for (k, &i) in keys.iter().enumerate() {
            key_index[i] = Some(k)
        }
        if grouped {
            for (i, n) in targets.iter().enumerate() {
                if !n.aggregate && key_index[i].is_none() {
                    return Err(invalid(n.pos, "uncovered GROUP BY target"));
                }
            }
        }
        let pivot = if let [a, b] = s.pivot_by.as_slice() {
            let find = |e: &Expr| {
                reference(e, &columns)?.ok_or_else(|| invalid(e.pos, "unknown pivot column"))
            };
            let (x, y) = (find(a)?, find(b)?);
            if x == y {
                return Err(invalid(b.pos, "duplicate pivot column"));
            }
            if !grouped {
                return Err(Error::new("TypeError", b.pos, "pivot requires grouping"));
            }
            if !keys.contains(&y) {
                return Err(invalid(b.pos, "pivot column must be grouped"));
            }
            Some((x, y))
        } else {
            None
        };
        if !execute {
            return Ok(Output {
                columns,
                rows: Vec::new(),
            });
        }
        let transformed;
        let entries = if period != Period::default() {
            transformed = self.ledger.period(self.entries, period, self.options)?;
            &transformed[..]
        } else {
            self.entries
        };
        let balance = std::cell::RefCell::new(Inventory::default());
        let mut groups = vec![];
        let mut by_key = HashMap::new();
        let mut rows = vec![];
        let mut last = (tables::Row::default(), None);
        type Input<'a> = (tables::Row<'a>, Option<&'a [V]>);
        let source: Box<dyn Iterator<Item = Input<'_>> + '_> = if let Some(data) = &sub {
            Box::new(
                data.rows
                    .iter()
                    .map(|values| (tables::Row::default(), Some(values.as_slice()))),
            )
        } else {
            Box::new(tables::rows(table, entries).map(|r| (r, None)))
        };
        'scan: for (row, values) in source {
            // HAVING and hidden sort expressions see the final scanned row.
            last = (row, values);
            let f = Frame {
                cx: self,
                columns: &schema,
                row,
                sub: values,
                balance: Some(&balance),
                read: std::cell::Cell::new(false),
                aggregates: &[],
            };
            for n in &filters {
                if !predicate(n, &f)? {
                    continue 'scan;
                }
            }
            if grouped {
                let key = keys
                    .iter()
                    .map(|&i| targets[i].eval(&f))
                    .collect::<Result<Vec<_>>>()?;
                if key.iter().any(|v| {
                    matches!(
                        v,
                        V::Dict(_)
                            | V::OrderedDict(_)
                            | V::List(_)
                            | V::Entry(_)
                            | V::Set(_)
                            | V::Inventory(_)
                    )
                }) {
                    return Err(Error::new("TypeError", s.pos, "unhashable group"));
                }
                let i = *by_key.entry(key).or_insert_with_key(|key| {
                    groups.push(Group {
                        key: key.clone(),
                        states: compiler.aggregates.iter().map(Aggregate::initial).collect(),
                    });
                    groups.len() - 1
                });
                for (agg, state) in compiler.aggregates.iter().zip(&mut groups[i].states) {
                    agg.update(state, &f)?
                }
            } else {
                rows.push(
                    targets
                        .iter()
                        .map(|n| n.eval(&f))
                        .collect::<Result<Vec<_>>>()?,
                )
            }
        }
        for group in groups {
            let f = Frame {
                cx: self,
                columns: &schema,
                row: last.0,
                sub: last.1,
                balance: Some(&balance),
                read: std::cell::Cell::new(true),
                aggregates: &group.states,
            };
            if let Some(h) = &having
                && !predicate(h, &f)?
            {
                continue;
            }
            let mut row = Vec::with_capacity(targets.len());
            for (i, n) in targets.iter().enumerate() {
                row.push(if let Some(k) = key_index[i] {
                    group.key[k].clone()
                } else {
                    n.eval(&f)?
                })
            }
            rows.push(row)
        }
        if !order.is_empty() {
            let mut invalid_order = false;
            let mut null_operand = false;
            rows.sort_by(|a, b| {
                for &(i, desc) in &order {
                    let (x, y) = if desc { (&b[i], &a[i]) } else { (&a[i], &b[i]) };
                    // NULL < amount works, but the reverse comparison reads attributes of NULL.
                    null_operand |= matches!((x, y), (V::Amount(_) | V::Position(_), V::Null));
                    let c = sort_key(x, y, &mut invalid_order);
                    if !c.is_eq() {
                        return c;
                    }
                }
                Ordering::Equal
            });
            if null_operand {
                return Err(Error::new(
                    "AttributeError",
                    s.pos,
                    "NULL has no sort attributes",
                ));
            }
            if invalid_order {
                return Err(Error::new("TypeError", s.pos, "unordered sort keys"));
            }
        }
        for row in &mut rows {
            row.truncate(visible)
        }
        if s.distinct {
            if visible == 1 && columns[0].datatype == "set" {
                return Err(Error::new("SyntaxError", s.pos, "single set DISTINCT"));
            }
            let mut seen = HashSet::new();
            rows.retain(|r| seen.insert(r.clone()))
        }
        if let Some(n) = s.limit {
            if n > i64::MAX as u64 {
                return Err(Error::new(
                    "ValueError",
                    s.pos,
                    "Stop argument for islice() must be None or an integer: 0 <= x <= sys.maxsize.",
                ));
            }
            rows.truncate(usize::try_from(n).unwrap_or(usize::MAX));
        }
        let output = Output { columns, rows };
        if let Some((x, y)) = pivot {
            output.pivot(x, y, s.pos)
        } else {
            Ok(output)
        }
    }
}
fn resolve(
    expr: &Expr,
    columns: &[Column],
    targets: &mut Vec<Node>,
    compiler: &mut Compiler<'_>,
) -> Result<usize> {
    if let Some(i) = reference(expr, columns)? {
        return Ok(i);
    }
    let n = compiler.compile(expr)?;
    if let Some(i) = targets.iter().position(|a| *a == n) {
        return Ok(i);
    }
    targets.push(n);
    Ok(targets.len() - 1)
}
impl Output {
    fn into_table(mut self) -> Self {
        let mut indexes = HashMap::new();
        let mut keep = Vec::new();
        for (i, c) in self.columns.iter().enumerate() {
            let slot = *indexes.entry(&c.name).or_insert_with(|| {
                keep.push(i);
                keep.len() - 1
            });
            keep[slot] = i;
        }
        if keep.len() != self.columns.len() {
            self.columns = keep.iter().map(|&i| self.columns[i].clone()).collect();
            for r in &mut self.rows {
                *r = keep
                    .iter()
                    .map(|&i| std::mem::replace(&mut r[i], V::Null))
                    .collect()
            }
        }
        self
    }
    fn pivot(mut self, x: usize, y: usize, pos: usize) -> Result<Self> {
        let mut columns = vec![Column {
            name: format!("{}/{}", self.columns[x].name, self.columns[y].name),
            datatype: self.columns[x].datatype.clone(),
        }];
        let metrics: Vec<_> = (0..self.columns.len())
            .filter(|&i| i != x && i != y)
            .collect();
        let mut labels: Vec<_> = self.rows.iter().map(|r| r[y].clone()).collect();
        let mut invalid_order = false;
        labels.sort_by(|a, b| sort_key(a, b, &mut invalid_order));
        self.rows
            .sort_by(|a, b| sort_key(&a[x], &b[x], &mut invalid_order));
        if invalid_order {
            return Err(Error::new("TypeError", pos, "unordered pivot keys"));
        }
        labels.dedup();
        if labels.len() > 1 && labels.contains(&V::Null)
            || self.rows.len() > 1 && self.rows.iter().any(|r| r[x] == V::Null)
        {
            return Err(Error::new("TypeError", pos, "null pivot keys"));
        }
        let mut offsets = HashMap::new();
        for label in labels {
            let prefix = render::string(&label, false);
            offsets.insert(label, columns.len());
            for &i in &metrics {
                let c = &self.columns[i];
                columns.push(Column {
                    name: if metrics.len() == 1 {
                        prefix.clone()
                    } else {
                        format!("{prefix}/{}", c.name)
                    },
                    datatype: c.datatype.clone(),
                })
            }
        }
        let mut rows: Vec<Vec<V>> = vec![];
        for r in self.rows {
            if rows.last().is_none_or(|v| v[0] != r[x]) {
                let mut v = vec![V::Null; columns.len()];
                v[0] = r[x].clone();
                rows.push(v)
            }
            let offset = offsets[&r[y]];
            let last = rows.last_mut().expect("pivot row");
            for (j, &i) in metrics.iter().enumerate() {
                last[offset + j] = r[i].clone()
            }
        }
        Ok(Output { columns, rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bql_17_compare_is_antisymmetric_and_transitive() {
        let mut seed = 123_u64;
        let mut random = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed >> 32
        };
        let mut values = vec![V::Null];
        for _ in 0..40 {
            let n = (random() % 32) as i64;
            let date = Date::new(2020, 1, (n % 28 + 1) as u8).unwrap();
            let source = superbean_types::Source::file("test.bean", n as u32);
            let units = Amount {
                number: n.to_string().parse().unwrap(),
                currency: "USD".into(),
            };
            let cost = Cost {
                number: units.number.clone(),
                currency: "EUR".into(),
                date: Some(date),
                label: None,
            };
            let position = Position {
                units: units.clone(),
                cost: Some(cost.clone()),
            };
            let mut inventory = Inventory::default();
            inventory.add_position(position.clone()).unwrap();
            let account = Account::from("Assets:A");
            let entry = Directive {
                source,
                meta: Metadata::default(),
                date,
                span: None,
                entry: Entry::Close {
                    account: account.clone(),
                },
            };
            let posting = Posting {
                account,
                units: units.clone(),
                cost: None,
                price: None,
                flag: None,
                meta: None,
                source: None,
                span: None,
            };
            let tags: BTreeSet<_> = (0..5)
                .filter(|i| n & (1 << i) != 0)
                .map(|i| i.to_string())
                .collect();
            let pair = ("key".to_owned(), V::Int(n));
            values.extend([
                V::Bool(n % 2 == 0),
                V::Int(n),
                V::BigInt(BigInt::from(n)),
                V::Dec(units.number.clone()),
                V::Str(n.to_string()),
                V::Date(date),
                V::Interval(n, 0, false),
                V::Set(tags.clone()),
                V::FrozenSet(tags.clone()),
                V::List(vec![V::Set(tags)]),
                V::Tuple(vec![V::Int(n)]),
                V::Dict(BTreeMap::from([pair.clone()])),
                V::OrderedDict(vec![pair]),
                V::Amount(units),
                V::Position(position),
                V::Cost(cost),
                V::Inventory(inventory),
                V::Entry(Arc::new(entry)),
                V::Posting(Arc::new(posting)),
                V::Booking(Booking::Strict),
            ]);
        }
        let mut pick = || &values[random() as usize % values.len()];
        for _ in 0..100_000 {
            let (a, b, c) = (pick(), pick(), pick());
            let ab = compare(a, b);
            assert_eq!(ab, compare(b, a).reverse());
            if ab.is_le() && compare(b, c).is_le() {
                assert!(compare(a, c).is_le(), "{a:?} <= {b:?} <= {c:?}");
            }
        }
    }
}
