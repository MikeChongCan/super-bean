#![no_main]

use arbitrary::{Result, Unstructured};
use superbean_booking::book;
use superbean_types::*;
use libfuzzer_sys::fuzz_target;

const SPAN: Span = Span { start: 0, end: 0 };
const CURRENCIES: [&str; 3] = ["USD", "EUR", "ABC"];
const ACCOUNTS: [&str; 3] = ["Assets:Fund", "Assets:Cash", "Equity:Funding"];
const METHODS: [Booking; 7] = [
    Booking::Strict,
    Booking::StrictWithSize,
    Booking::Fifo,
    Booking::Lifo,
    Booking::Hifo,
    Booking::None,
    Booking::Average,
];

fn amount_number(data: &mut Unstructured<'_>) -> Result<Decimal> {
    let coefficient: i8 = data.arbitrary()?;
    let exponent = data.int_in_range(-5..=1)?;
    Ok(format!("{coefficient}e{exponent}")
        .parse()
        .expect("decimal"))
}

fn field<T>(
    data: &mut Unstructured<'_>,
    decode: impl FnOnce(&mut Unstructured<'_>) -> Result<T>,
) -> Result<Field<T>> {
    if data.int_in_range(0..=3)? == 0 {
        Ok(Field::Missing)
    } else {
        Ok(Field::Known(decode(data)?))
    }
}

fn amount(data: &mut Unstructured<'_>) -> Result<ParsedAmount> {
    Ok(ParsedAmount {
        number: field(data, amount_number)?,
        currency: field(data, |input| Ok((*input.choose(&CURRENCIES)?).into()))?,
    })
}

fn posting(data: &mut Unstructured<'_>, line: u32) -> Result<ParsedPosting> {
    let account = (*data.choose(&ACCOUNTS)?).into();
    let units = field(data, amount)?;
    let cost = if data.arbitrary()? {
        let number_per = field(data, amount_number)?;
        let number_total = if data.arbitrary()? {
            Some(field(data, amount_number)?)
        } else {
            None
        };
        Some(CostSpec {
            number_per,
            number_total,
            currency: field(data, |input| Ok((*input.choose(&CURRENCIES)?).into()))?,
            date: if data.arbitrary()? {
                Some(Date::new(1999, 12, data.int_in_range(1..=31)?).expect("date"))
            } else {
                None
            },
            label: if data.arbitrary()? {
                Some(data.choose(&["a", "b", "c"])?.to_string())
            } else {
                None
            },
            merge: data.int_in_range(0..=7)? == 0,
        })
    } else {
        None
    };
    let price = match data.int_in_range(0..=3)? {
        0 => Some(PriceSpec::Unit(amount(data)?)),
        1 => Some(PriceSpec::Total(amount(data)?)),
        _ => None,
    };
    Ok(ParsedPosting {
        account,
        units,
        cost,
        price,
        flag: None,
        meta: Some(Metadata::default()),
        source: Some(Source::file("fuzz.bean", line)),
        span: SPAN,
    })
}

fn directive(date: Date, line: u32, entry: Entry<ParsedPosting>) -> ParsedDirective {
    ParsedDirective {
        source: Source::file("fuzz.bean", line),
        span: SPAN,
        meta: Metadata::default(),
        date,
        entry,
    }
}

fn transaction(data: &mut Unstructured<'_>, index: u32) -> Result<ParsedDirective> {
    let date = Date::new(2000, 1, data.int_in_range(1..=31)?).expect("date");
    let line = 5 + index * 7;
    let mut postings = Vec::new();
    for offset in 1..=data.int_in_range(1..=6)? {
        postings.push(posting(data, line + offset)?);
    }
    Ok(directive(
        date,
        line,
        Entry::Transaction(TransactionData {
            flag: '*',
            payee: None,
            narration: "fuzz".into(),
            tags: Default::default(),
            links: Default::default(),
            postings,
        }),
    ))
}

fn input(data: &mut Unstructured<'_>) -> Result<(Vec<ParsedDirective>, Options)> {
    let options = Options {
        booking_method: *data.choose(&METHODS)?,
        infer_tolerance_from_cost: data.arbitrary()?,
        use_precise_interpolation: data.arbitrary()?,
        ..Options::default()
    };
    let mut entries = Vec::new();
    for (i, account) in ACCOUNTS.into_iter().enumerate() {
        entries.push(directive(
            Date::new(1999, 1, 1).expect("date"),
            i as u32 + 1,
            Entry::Open {
                account: account.into(),
                currencies: None,
                booking: data
                    .arbitrary::<bool>()?
                    .then(|| data.choose(&METHODS).copied())
                    .transpose()?,
            },
        ));
    }
    for i in 0..32 {
        if data.is_empty() {
            break;
        }
        match transaction(data, i) {
            Ok(tx) => entries.push(tx),
            Err(_) => break,
        }
    }
    entries.sort_by_key(ParsedDirective::sort_key);
    Ok((entries, options))
}

fuzz_target!(|bytes: &[u8]| {
    let mut data = Unstructured::new(bytes);
    if let Ok((entries, options)) = input(&mut data) {
        let _ = book(&entries, &options);
    }
});
