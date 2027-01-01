//! Native plugin conversion. Python owns the mutable objects for one call.
use pyo3::{
    prelude::*,
    types::{PyDict, PyFrozenSet, PyList, PyString},
};
use pythonize::{depythonize, pythonize};
use std::collections::{BTreeSet, HashMap};
use superbean_plugin::{Body, PluginState, Request};
use superbean_types::{Amount, Date, Decimal, Directive, Entry, Metadata, Source, Span, Value};

type Object<'py> = Bound<'py, PyAny>;

struct Objects<'py> {
    py: Python<'py>,
    codec: Bound<'py, PyModule>,
    data: Object<'py>,
    transaction: Object<'py>,
    posting: Object<'py>,
    meta: Object<'py>,
    empty: Object<'py>,
    default: Object<'py>,
    dates: HashMap<Date, Object<'py>>,
    numbers: HashMap<String, Object<'py>>,
    amounts: HashMap<(String, String), Object<'py>>,
}

impl<'py> Objects<'py> {
    fn date(&mut self, d: Date) -> PyResult<Object<'py>> {
        if let Some(value) = self.dates.get(&d) {
            return Ok(value.clone());
        }
        let value = self.codec.getattr("date")?.call1(d.ymd())?;
        self.dates.insert(d, value.clone());
        Ok(value)
    }

    // Numeric equality loses scale and signed zero. Cache by exact decimal text.
    fn number(&mut self, text: String) -> PyResult<Object<'py>> {
        if let Some(value) = self.numbers.get(&text) {
            return Ok(value.clone());
        }
        let value = self.codec.getattr("Decimal")?.call1((&text,))?;
        self.numbers.insert(text, value.clone());
        Ok(value)
    }

    fn amount(&mut self, amount: &Amount) -> PyResult<Object<'py>> {
        let key = (amount.number.to_string(), amount.currency.to_string());
        if let Some(value) = self.amounts.get(&key) {
            return Ok(value.clone());
        }
        let number = self.number(key.0.clone())?;
        let value = self
            .data
            .getattr("Amount")?
            .call1((number, PyString::intern(self.py, &key.1)))?;
        self.amounts.insert(key, value.clone());
        Ok(value)
    }

    fn names(&self, names: &BTreeSet<String>) -> PyResult<Object<'py>> {
        if names.is_empty() {
            return Ok(self.empty.clone());
        }
        Ok(
            PyFrozenSet::new(self.py, names.iter().map(|s| PyString::intern(self.py, s)))?
                .into_any(),
        )
    }

    fn metadata(
        &mut self,
        fields: Option<&Metadata>,
        source: Option<&Source>,
        span: Option<Span>,
    ) -> PyResult<Object<'py>> {
        let py = self.py;
        if fields.is_none() && source.is_none() {
            return Ok(py.None().into_bound(py));
        }
        let mut pairs = fields.into_iter().flat_map(Metadata::iter);
        let tolerances = match (pairs.next(), pairs.next()) {
            (None, None) => None,
            (Some(("__tolerances__", Value::Dict(values))), None)
                if values.iter().all(|(_, v)| matches!(v, Value::Number(_))) =>
            {
                let d = PyDict::new(py);
                for (key, v) in values.iter() {
                    if let Value::Number(n) = v {
                        d.set_item(PyString::intern(py, key), self.number(n.to_string())?)?;
                    }
                }
                Some(d)
            }
            _ => {
                return self.codec.call_method1(
                    "_Meta",
                    (
                        pythonize(py, &fields)?,
                        pythonize(py, &source)?,
                        pythonize(py, &span)?,
                    ),
                );
            }
        };
        let location = source.map(|s| (PyString::intern(py, &s.filename), s.line, s.generated));
        self.meta.call1((
            location,
            span.map(|s| (s.start, s.end)),
            fields.is_none(),
            tolerances,
            &self.default,
        ))
    }

    fn entry(&mut self, entry: &Directive) -> PyResult<Object<'py>> {
        let py = self.py;
        let date = self.date(entry.date)?;
        let meta = self.metadata(Some(&entry.meta), Some(&entry.source), entry.span)?;
        let account = |a: &superbean_types::Account| PyString::intern(py, a.as_str());
        match &entry.entry {
            Entry::Transaction(tx) => {
                let postings = PyList::empty(py);
                for p in &tx.postings {
                    let units = self.amount(&p.units)?;
                    let price = p.price.as_ref().map(|a| self.amount(a)).transpose()?;
                    let cost = if let Some(c) = &p.cost {
                        let n = self.number(c.number.to_string())?;
                        let d = c.date.map(|v| self.date(v)).transpose()?;
                        Some(self.data.getattr("Cost")?.call1((
                            n,
                            PyString::intern(py, c.currency.as_str()),
                            d,
                            &c.label,
                        ))?)
                    } else {
                        None
                    };
                    let fields = self.metadata(p.meta.as_ref(), p.source.as_ref(), p.span)?;
                    postings.append(self.posting.call1((
                        account(&p.account),
                        units,
                        cost,
                        price,
                        p.flag,
                        fields,
                    ))?)?;
                }
                if !meta.get_type().is(&self.meta) {
                    self.codec
                        .call_method1("_set_tolerances", (&meta, &self.default))?;
                }
                self.transaction.call1((
                    meta,
                    date,
                    tx.flag,
                    &tx.payee,
                    &tx.narration,
                    self.names(&tx.tags)?,
                    self.names(&tx.links)?,
                    postings,
                ))
            }
            Entry::Open {
                account: a,
                currencies,
                booking,
            } => {
                let method = booking
                    .map(|b| self.data.getattr("Booking")?.get_item(pythonize(py, &b)?))
                    .transpose()?;
                let codes = currencies
                    .as_ref()
                    .map(|v| PyList::new(py, v.iter().map(|s| PyString::intern(py, s.as_str()))))
                    .transpose()?;
                self.data
                    .call_method1("Open", (meta, date, account(a), codes, method))
            }
            Entry::Close { account: a } => {
                self.data.call_method1("Close", (meta, date, account(a)))
            }
            Entry::Commodity { currency } => self.data.call_method1(
                "Commodity",
                (meta, date, PyString::intern(py, currency.as_str())),
            ),
            Entry::Balance {
                account: a,
                amount,
                tolerance,
                diff_amount,
            } => {
                let amount = self.amount(amount)?;
                let tol = tolerance
                    .as_ref()
                    .map(|v: &Decimal| self.number(v.to_string()))
                    .transpose()?;
                let diff = diff_amount.as_ref().map(|v| self.amount(v)).transpose()?;
                self.data
                    .call_method1("Balance", (meta, date, account(a), amount, tol, diff))
            }
            Entry::Pad {
                account: a,
                source_account,
            } => self
                .data
                .call_method1("Pad", (meta, date, account(a), account(source_account))),
            Entry::Note {
                account: a,
                comment,
                tags,
                links,
            } => self.data.call_method1(
                "Note",
                (
                    meta,
                    date,
                    account(a),
                    comment,
                    self.names(tags)?,
                    self.names(links)?,
                ),
            ),
            Entry::Document {
                account: a,
                filename,
                tags,
                links,
            } => self.data.call_method1(
                "Document",
                (
                    meta,
                    date,
                    account(a),
                    filename,
                    self.names(tags)?,
                    self.names(links)?,
                ),
            ),
            Entry::Price { currency, amount } => {
                let amount = self.amount(amount)?;
                self.data.call_method1(
                    "Price",
                    (meta, date, PyString::intern(py, currency.as_str()), amount),
                )
            }
            Entry::Query { name, query_string } => self
                .data
                .call_method1("Query", (meta, date, name, query_string)),
            Entry::Event {
                event_type,
                description,
            } => self
                .data
                .call_method1("Event", (meta, date, event_type, description)),
            Entry::Custom {
                custom_type,
                values,
            } => {
                let items = self
                    .codec
                    .call_method1("_custom_values", (pythonize(py, values)?,))?;
                self.data
                    .call_method1("Custom", (meta, date, custom_type, items))
            }
        }
    }
}

// Hold strong references so removing an object cannot recycle its address.
// Only immutable leaves qualify. Other metadata always takes the full path.
struct Snapshot<'py> {
    record: Object<'py>,
    postings: Vec<Object<'py>>,
    maps: Vec<(Bound<'py, PyDict>, Bound<'py, PyDict>)>,
}
impl<'py> Snapshot<'py> {
    fn capture(entry: &Directive, record: &Object<'py>) -> PyResult<Option<Self>> {
        let Entry::Transaction(tx) = &entry.entry else {
            return Ok(None);
        };
        let mut maps = Vec::new();
        let postings = record.get_item(7)?.extract::<Vec<Object>>()?;
        for (obj, fields) in std::iter::once((record.get_item(0), Some(&entry.meta))).chain(
            postings
                .iter()
                .zip(&tx.postings)
                .map(|(p, src)| (p.get_item(5), src.meta.as_ref())),
        ) {
            let obj = obj?;
            if obj.is_none() {
                continue;
            }
            let dict = obj.cast_into::<PyDict>()?;
            for (key, v) in fields.into_iter().flat_map(Metadata::iter) {
                match v {
                    Value::Dict(values)
                        if key == "__tolerances__"
                            && values.iter().all(|(_, n)| matches!(n, Value::Number(_))) =>
                    {
                        let Some(sub) = dict.get_item(key)? else {
                            return Ok(None);
                        };
                        let sub = sub.cast_into::<PyDict>()?;
                        maps.push((sub.clone(), sub.copy()?));
                    }
                    Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Null => (),
                    _ => return Ok(None),
                }
            }
            maps.push((dict.clone(), dict.copy()?));
        }
        Ok(Some(Self {
            record: record.clone(),
            postings,
            maps,
        }))
    }

    fn same(&self, current: &Object<'py>, rows: &Bound<'py, PyList>) -> PyResult<bool> {
        for i in [0, 1, 5, 6, 7] {
            if !self.record.get_item(i)?.is(&current.get_item(i)?) {
                return Ok(false);
            }
        }
        Ok(rows.len() == self.postings.len()
            && rows.iter().zip(&self.postings).all(|(a, b)| a.is(b))
            && self.maps.iter().all(|(a, b)| {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|((k, v), (key, value))| k.is(&key) && v.is(&value))
            }))
    }
}

pub(super) fn invoke<'py>(
    py: Python<'py>,
    module: &Object<'py>,
    request: Request,
) -> PyResult<Body> {
    let gc = py.import("gc")?;
    let old = gc
        .call_method0("get_threshold")?
        .extract::<(usize, usize, usize)>()?;
    let limit = (old.0.max(request.state.entries.len() * 32), old.1, old.2);
    if old.0 == 0 || limit == old {
        return convert(py, module, request);
    }
    gc.call_method1("set_threshold", limit)?;
    let result = convert(py, module, request);
    if gc
        .call_method0("get_threshold")?
        .extract::<(usize, usize, usize)>()?
        == limit
    {
        gc.call_method1("set_threshold", old)?;
    }
    result
}

fn convert<'py>(py: Python<'py>, module: &Object<'py>, request: Request) -> PyResult<Body> {
    let codec = py.import("beancount._codec")?;
    let data = codec.getattr("data")?;
    let options =
        codec.call_method1("decode_options", (pythonize(py, &request.state.options)?,))?;
    let mut objects = Objects {
        py,
        transaction: data.getattr("Transaction")?,
        posting: data.getattr("Posting")?,
        empty: data.getattr("EMPTY_SET")?,
        meta: codec.getattr("_NativeMeta")?,
        default: options
            .get_item("inferred_tolerance_default")?
            .call_method1("get", ("*", codec.getattr("ZERO")?))?,
        dates: HashMap::new(),
        numbers: HashMap::new(),
        amounts: HashMap::new(),
        codec,
        data,
    };
    let entries = PyList::empty(py);
    let mut originals = HashMap::new();
    for entry in request.state.entries {
        let obj = objects.entry(&entry)?;
        if let Some(snapshot) = Snapshot::capture(&entry, &obj)? {
            originals.insert(obj.get_item(7)?.as_ptr(), (snapshot, entry));
        }
        entries.append(obj)?;
    }
    let params = PyDict::new(py);
    params.set_item("module", request.module)?;
    params.set_item("config", request.config)?;
    params.set_item("files", pythonize(py, &request.files)?)?;
    let result = module.call_method1("apply", (params, entries, &options))?;
    let output = result.get_item(0)?;
    let mut entries = Vec::with_capacity(output.len()?);
    for obj in output.try_iter()? {
        let obj = obj?;
        if obj.get_type().is(&objects.transaction)
            && let rows = obj.get_item(7)?
            && let Some((snapshot, mut original)) = originals.remove(&rows.as_ptr())
            && snapshot.same(&obj, rows.cast::<PyList>()?)?
            && let Entry::Transaction(tx) = &mut original.entry
        {
            tx.flag = obj.get_item(2)?.extract()?;
            tx.payee = obj.get_item(3)?.extract()?;
            tx.narration = obj.get_item(4)?.extract()?;
            entries.push(original);
            continue;
        }
        entries.push(depythonize(
            &objects.codec.call_method1("encode_entry", (obj,))?,
        )?);
    }
    let mut diagnostics = request.state.diagnostics;
    for error in result.get_item(1)?.try_iter()? {
        diagnostics.push(depythonize(
            &objects.codec.call_method1("encode_error", (error?,))?,
        )?);
    }
    let options = depythonize(&objects.codec.call_method1("encode_options", (options,))?)?;
    Ok(Body::Success(Box::new(PluginState {
        entries,
        options,
        diagnostics,
    })))
}
