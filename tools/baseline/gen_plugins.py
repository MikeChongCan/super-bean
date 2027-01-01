"""Generate and compare seeded plugin ledgers against Beancount 3.2.3.

Run from tools/baseline with uv run python gen_plugins.py. Pass --candidate
with a load-mode JSON Lines command to check parity. Use --output to keep
the generated ledgers and --count 2 --combinations 4 for a small sample.
Pass --plugin-adapter to build and compare the explicit native plugin stage
using baseline-booked directives.
"""

import argparse
import difflib
import json
import os
import random
import re
import shlex
import subprocess
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from contextlib import nullcontext
from copy import deepcopy
from datetime import date, timedelta
from itertools import repeat
from pathlib import Path
from tempfile import TemporaryDirectory

from baseline import dump, export

ROOT = Path(__file__).resolve().parents[2]
PLUGINS = (
    "auto",
    "auto_accounts",
    "check_average_cost",
    "check_closing",
    "check_commodity",
    "check_drained",
    "close_tree",
    "coherent_cost",
    "commodity_attr",
    "currency_accounts",
    "implicit_prices",
    "leafonly",
    "noduplicates",
    "nounused",
    "onecommodity",
    "pedantic",
    "sellgains",
    "unique_prices",
)
CONFIGS = {
    "check_average_cost": (None, "", "0.01", "0.5", "1", "0.0", "1e-2", "bad"),
    "check_commodity": (
        None,
        "",
        "{}",
        "{'Assets:.*': 'USD'}",
        "{'[': 'USD'}",
        "{'.*': '.*'}",
        "[]",
        "{2: 'CAD'}",
        "bad",
    ),
    "commodity_attr": (
        "{'kind': ['cash']}",
        "{r'ki' u'nd': ('''cash''', b'a', ..., 2j)}",
        "{'kind': [1+2j, 'cash']}",
        "{'kind': set()}",
        "{'kind': {'cash': True}}",
        "{'kind': [0x1, False]}",
        None,
        "",
        "{}",
        "{'kind': ['stock']}",
        "{'kind': None}",
        "{'kind': ('cash', 'stock')}",
        "{'kind': {1,2}}",
        "{'kind': True}",
        "{'kind': [[]]}",
        "{'kind': 'cash'}",
        "[]",
        "bad",
    ),
    "currency_accounts": ("Equity:Trading", None, "", "Equity:Conversion", "bad"),
    "onecommodity": (
        None,
        "",
        "Assets:.*",
        "Equity:.*",
        "(?i)assets:.*",
        "^(?!Equity).*",
        "Assets:[A-Z]{1,3}",
        "[",
    ),
}
VARIANTS = {
    "auto": ("2000-01-01 open Assets:A USD", '2000-01-03 note Assets:C "memo"'),
    "auto_accounts": (
        "2000-01-01 open Assets:A USD",
        "2000-01-03 balance Assets:C 0 USD",
    ),
    "check_average_cost": ('2000-01-01 open Assets:C "AVERAGE"',),
    "check_closing": ("2000-01-03 balance Assets:A 1 USD",),
    "check_commodity": (
        "2000-01-03 price EUR 1.25 USD",
        "2000-01-01 open Assets:Stock CAD",
        '2000-01-02 * "buy"\n  Assets:Stock 2 ABC {1 USD} @ 2 USD\n  Equity:B -2 USD',
        "2000-01-03 balance Assets:A 1 USD",
    ),
    "check_drained": (
        "2000-01-05 balance Assets:A 1 USD",
        "2000-01-04 balance Assets:A 0 USD",
        "2000-01-01 open Assets:C EUR",
    ),
    "close_tree": ("2000-01-01 open Assets:A:X:Y", "2000-01-03 close Assets:A:X"),
    "coherent_cost": ("2000-01-01 commodity ABC", "2000-01-03 price ABC 2 EUR"),
    "commodity_attr": (
        '2000-01-02 commodity EUR\n  kind: "stock"',
        "2000-01-02 commodity EUR\n  kind: 1",
    ),
    "currency_accounts": (
        '2000-01-03 * "exchange"\n  Assets:A 2 ABC @@ 6 USD\n  Equity:B -6 USD',
    ),
    "implicit_prices": (
        "2000-01-02 price ABC 1 USD",
        '2000-01-04 * "buy"\n  Assets:C 3 ABC {2 USD}\n  Equity:B -6 USD\n2000-01-05 * "reduce"\n  Assets:C -1 ABC {}\n  Equity:B 2 USD',
        '2000-01-04 * "two"\n  Assets:C 1 ABC @ 2 USD\n  Assets:D 2 ABC @ 2 USD\n  Equity:B -6 USD',
        '2000-01-03 * "exchange"\n  Assets:A 2 ABC @ 3 EUR\n  Equity:B',
    ),
    "leafonly": ("2000-01-01 open Assets:A:X:Y", "2000-01-04 balance Assets:A 1 USD"),
    "noduplicates": ("2000-01-01 commodity USD\n2000-01-01 commodity USD",),
    "nounused": (
        '2000-01-02 note Assets:A "memo"',
        "2000-01-02 balance Assets:A 0 USD",
    ),
    "onecommodity": (
        "2000-01-03 balance Assets:A 0 CAD",
        "2000-01-01 open Assets:C USD,EUR",
    ),
    "pedantic": ("2000-01-01 open Assets:C", "2000-01-01 open Assets:A:X"),
    "sellgains": ('2000-01-04 * "sale"\n  Assets:A -1 ABC {} @@ 5 USD\n  Equity:B',),
    "unique_prices": ("2000-01-02 price ABC 1.0 USD", "2000-01-02 price ABC 2 EUR"),
}


def read_templates():
    return {
        name: tuple(
            (ROOT / f"tests/ledgers/plugins/PLUG-{number}-{case}.bean")
            .read_text()
            .split("\n", 1)[1]
            for case in ("good", "bad")
        )
        for number, name in enumerate(PLUGINS, 1)
    }


def directive(name, rng):
    configs = CONFIGS.get(name)
    config = None if not configs else rng.choice(configs)
    if not configs and rng.randrange(10) == 0:
        config = rng.choice(("", "unexpected"))
    line = f'plugin "beancount.plugins.{name}"'
    return line if config is None else line + " " + json.dumps(config)


def scenario(name, rng, templates):
    body = rng.choice(templates[name]).rstrip()
    if name == "check_closing":
        body = body.replace(
            "closing: TRUE",
            rng.choice(
                (
                    "closing: TRUE",
                    "closing: FALSE",
                    'closing: "yes"',
                    "closing: TRUE\n    marker: 2",
                )
            ),
        )
    elif name == "check_average_cost":
        body = body.replace('"NONE"', rng.choice(('"NONE"', '"NONE"', '"FIFO"')))
    elif name == "commodity_attr":
        body = body.replace(
            'kind: "cash"', rng.choice(('kind: "cash"', 'kind: "stock"', "kind: TRUE"))
        )
    elif name == "sellgains":
        body = body.replace(
            "@ 3 USD", rng.choice(("@ 3 USD", "@@ 3 USD", "@ 3.01 USD"))
        )
    entries = [body]
    entries.extend(extra for extra in VARIANTS[name] if rng.getrandbits(1))
    blocks = re.split(r"\n(?=2000-)", "\n".join(entries))
    if rng.getrandbits(1):
        rng.shuffle(blocks)
    start = date(2001, 1, 1) + timedelta(days=rng.randrange(7300))
    currency, asset = rng.sample(("USD", "EUR", "CAD", "GBP", "JPY", "XYZ"), 2)
    label = rng.choice(("Market", "Travel", "Trade", "Deposit"))
    day_gap = rng.randint(1, 4)
    return re.sub(
        r"2000-01-0([1-6])|\b(ABC|USD)\b",
        lambda m: (
            str(start + timedelta(days=(int(m[1]) - 1) * day_gap))
            if m[1]
            else {"ABC": asset, "USD": currency}[m[2]]
        ),
        "\n".join(blocks).replace('"t"', json.dumps(label)),
    )


def generate(directory, seed, count, combinations, selected):
    rng = random.Random(seed)
    templates = read_templates()
    groups = [(name, count) for name in selected] + [("combinations", combinations)]
    for group, size in groups:
        for index in range(size):
            if group == "combinations":
                names = rng.sample(selected, rng.randint(2, min(5, len(selected))))
                body = scenario(rng.choice(names), rng, templates)
                # Include an independent account tree in some ledgers.
                if rng.getrandbits(1):
                    other = scenario(rng.choice(names), rng, templates)
                    body += "\n" + re.sub(
                        r"\b(Assets|Income|Equity):", r"\1:Other:", other
                    )
            else:
                names = [group]
                body = scenario(group, rng, templates)
            path = directory / f"{group}-{index:05}.bean"
            path.write_text(
                "\n".join(directive(name, rng) for name in names) + "\n" + body + "\n"
            )
            yield group, path, len(names)


def diagnostics(result):
    return Counter(
        (error["class"], error["file"], error["line"]) for error in result["errors"]
    )


def changed(expected, control):
    before = Counter(map(dump, control["directives"]))
    after = Counter(map(dump, expected["directives"]))
    # A replacement has one removed value and one added value.
    modified = max(sum((after - before).values()), sum((before - after).values()))
    errors = sum((diagnostics(expected) - diagnostics(control)).values())
    return Counter(ledgers=1, changed_directives=modified, added_errors=errors)


def sort_close_tree_ties(directives, adapter):
    # Python hash randomization can reorder generated sibling closes at a tie.
    groups = {}
    for index, directive in enumerate(directives):
        if adapter:
            close = directive["entry"].get("Close")
            source = directive["source"]
            filename, line = source["filename"], source["line"]
            day = tuple(directive["date"])
        else:
            close = directive if directive["type"] == "Close" else None
            meta = dict(directive["meta"] or ())
            filename, line = meta.get("filename"), meta.get("lineno")
            day = directive["date"]
        if close and filename == "<beancount.plugins.close_tree>" and str(line) == "0":
            groups.setdefault(day, []).append((index, close["account"], directive))
    for group in groups.values():
        ordered = sorted(group, key=lambda item: item[1])
        for (index, _, _), (_, _, directive) in zip(group, ordered, strict=True):
            directives[index] = directive


def normalize(result, adapter):
    if adapter:
        for directive in result.get("directives", ()):
            # The baseline carries filename and line but no synthetic-source flag.
            directive["source"].pop("generated", None)
            for posting in (
                directive["entry"].get("Transaction", {}).get("postings", ())
            ):
                if posting["source"] is not None:
                    posting["source"].pop("generated", None)
    if "errors" in result:
        result = {
            **result,
            "errors": sorted(
                dump(list(key) + [count]) for key, count in diagnostics(result).items()
            ),
        }
    return result


def close_tree_order_only(expected, actual, adapter):
    if "directives" not in expected or "directives" not in actual:
        return False
    first, second = deepcopy(expected), deepcopy(actual)
    sort_close_tree_ties(first["directives"], adapter)
    sort_close_tree_ties(second["directives"], adapter)
    return first == second


def replay_ties(path, candidate, adapter):
    body = "booked_input(Path(sys.argv[1]))[1]" if adapter else "export(sys.argv[1])"
    code = f"import sys; from gen_plugins import Path, booked_input, dump, export; print(dump({body}))"
    checked = 0
    for seed in range(16):
        if str(seed) == os.environ.get("PYTHONHASHSEED"):
            continue
        checked += 1
        output = subprocess.check_output(
            [sys.executable, "-c", code, str(path)],
            cwd=Path(__file__).resolve().parent,
            env={**os.environ, "PYTHONHASHSEED": str(seed)},
        )
        if normalize(json.loads(output), adapter) == candidate:
            return checked, True
    return checked, False


def booked_input(path):
    from beancount import loader
    from beancount.core import data
    from beancount.parser import booking, parser

    entries, _, options = parser.parse_file(str(path))
    entries, _ = booking.book(data.sorted(entries), options)
    encoded_input = [booked_record(entry) for entry in entries]
    options["plugin_processing_mode"] = "raw"
    output, errors = loader.run_transformations(entries, [], options, None)
    expected = {
        "directives": [booked_record(entry) for entry in output],
        "errors": [
            {
                "class": type(error).__name__,
                "file": error.source.get("filename"),
                "line": str(error.source.get("lineno")),
            }
            for error in errors
        ],
    }
    return encoded_input, expected


def metadata_value(value):
    from decimal import Decimal

    if value is None:
        return "Null"
    if isinstance(value, (str, bool, Decimal)):
        kind = {str: "String", bool: "Bool", Decimal: "Number"}[type(value)]
        return {kind: str(value) if isinstance(value, Decimal) else value}
    if isinstance(value, dict):
        return {"Dict": [[key, metadata_value(item)] for key, item in value.items()]}
    raise TypeError(f"unsupported test metadata value {type(value).__name__}")


def split_metadata(metadata):
    if metadata is None:
        return None, None
    fields = metadata.copy()
    filename = fields.pop("filename", None)
    line = fields.pop("lineno", None)
    source = (
        None
        if filename is None
        else {
            "filename": filename,
            "line": line,
            "generated": filename.startswith("<"),
        }
    )
    return source, [[key, metadata_value(value)] for key, value in fields.items()]


def wire_value(value):
    from decimal import Decimal

    if isinstance(value, Decimal):
        return str(value)
    if isinstance(value, date):
        return [value.year, value.month, value.day]
    if hasattr(value, "_fields"):
        fields = value._asdict()
        if "meta" in fields:
            source, meta = split_metadata(fields.pop("meta"))
            fields.update(source=source, meta=meta, span=None)
        return {
            key: wire_value(item) if key != "meta" else item
            for key, item in fields.items()
        }
    if isinstance(value, (set, frozenset)):
        return sorted(value)
    if isinstance(value, (list, tuple)):
        return [wire_value(item) for item in value]
    if hasattr(value, "name"):  # Booking is an enum.
        return value.name
    return value


def booked_record(entry):
    fields = wire_value(entry)
    source, meta, span, day = (
        fields.pop(key) for key in ("source", "meta", "span", "date")
    )
    if type(entry).__name__ == "Event":
        fields["event_type"] = fields.pop("type")
    return {
        "source": source,
        "meta": meta,
        "span": span,
        "date": day,
        "entry": {type(entry).__name__: fields},
    }


def probe(task, candidate, mutation, adapter):
    group, path, plugin_count = task
    expected = export(path)
    lines = path.read_text().splitlines(keepends=True)
    header, body = lines[:plugin_count], lines[plugin_count:]
    control = path.with_suffix(".control.bean")
    control.write_text("".join("; " + line for line in header) + "".join(body))
    before = export(control)
    # Export uses the entry basename for source metadata.
    before = json.loads(dump(before).replace(control.name, path.name))
    control.unlink()
    counts = changed(expected, before)
    if candidate is None and mutation is None:
        return group, counts, None
    if candidate is not None:
        request = {"file": str(path), "mode": "load", "queries": []}
        if adapter:
            request["directives"], expected = booked_input(path)
        print(
            dump(request),
            file=candidate.stdin,
            flush=True,
        )
        response = candidate.stdout.readline()
        if not response:
            raise RuntimeError(f"candidate ended before answering {path}")
        actual = json.loads(response)
    else:
        original = Counter(map(dump, before["directives"]))
        remaining = []
        for entry in expected["directives"]:
            key = dump(entry)
            if original[key] or entry["type"] != mutation:
                remaining.append(entry)
            if original[key]:
                original[key] -= 1
        actual = {**expected, "directives": remaining}
    expected, actual = normalize(expected, adapter), normalize(actual, adapter)
    if expected == actual:
        return group, counts, None
    if candidate is not None and close_tree_order_only(expected, actual, adapter):
        checked, match = replay_ties(path, actual, adapter)
        counts["close_tree_replays"] = checked
        if match:
            counts["close_tree_hash_matches"] = 1
            return group, counts, None

    def lines(result):
        return json.dumps(
            result, ensure_ascii=False, sort_keys=True, indent=2
        ).splitlines(True)

    diff = "".join(
        difflib.unified_diff(
            lines(expected),
            lines(actual),
            str(path) + " baseline",
            str(path) + " candidate",
        )
    )
    return group, counts, diff


def batch(tasks, command, mutation, adapter):
    if command is None:
        return [probe(task, None, mutation, adapter) for task in tasks]
    with subprocess.Popen(
        shlex.split(command), text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as candidate:
        try:
            return [probe(task, candidate, None, adapter) for task in tasks]
        finally:
            candidate.stdin.close()


ADAPTER_SOURCE = r"""
//! Interim JSON Lines runner for tools/baseline/gen_plugins.py.

#![allow(dead_code)]

#[path = PLUGINS_PATH]
mod plugins;

use plugins::lookup;
use superbean_syntax::{Declaration, Limits, parse};
use superbean_types::Directive;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{BufRead, Write};

#[derive(Deserialize)]
struct Request {
    file: String,
    directives: Vec<Directive>,
}

fn response(request: Request) -> Value {
    let contents = std::fs::read(&request.file).expect("read ledger");
    let file = parse(&request.file, &contents, Limits::default());
    let mut options = file.options;
    options.filename = Some(request.file.clone());
    let mut directives = request.directives;
    let mut errors = Vec::new();
    for statement in file.declarations {
        if let Declaration::Plugin(name, config) = statement.declaration {
            let Some(plugin) = lookup(&name) else {
                return json!({"error": format!("missing plugin {name}")});
            };
            match plugin(directives.clone(), &mut options, config.as_deref()) {
                Ok((new, diagnostics)) => {
                    directives = new;
                    directives.sort_by_key(Directive::sort_key);
                    errors.extend(diagnostics.into_iter().map(|error| {
                        json!({
                            "class": error.class(),
                            "file": error.source.filename,
                            "line": error.source.line.to_string(),
                        })
                    }));
                }
                Err(_) => errors.push(json!({"class": "LoadError", "file": "<load>", "line": "0"})),
            }
        }
    }
    json!({"directives": directives, "errors": errors})
}

fn main() -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let result = match serde_json::from_str(&line?) {
            Ok(request) => response(request),
            Err(error) => json!({"error": error.to_string()}),
        };
        serde_json::to_writer(&mut out, &result)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
"""


def build_adapter(directory):
    source = directory / "main.rs"
    plugins = ROOT / "crates/engine/src/plugins/mod.rs"
    source.write_text(ADAPTER_SOURCE.replace("PLUGINS_PATH", json.dumps(str(plugins))))
    manifest = directory / "Cargo.toml"
    dependencies = "\n".join(
        f"superbean-{crate} = {{ path = {json.dumps(str(ROOT / 'crates' / crate))} }}"
        for crate in ("booking", "syntax", "types")
    )
    manifest.write_text(
        '[package]\nname = "superbean-plugin-adapter"\nversion = "0.1.0"\nedition = "2024"\n'
        f'[[bin]]\nname = "superbean-plugin-adapter"\npath = {json.dumps(str(source))}\n'
        f"[dependencies]\n{dependencies}\n"
        'serde = { version = "1", features = ["derive"] }\nserde_json = "1"\n'
        'unicode-general-category = "1"\nchrono = { version = "0.4", default-features = false, features = ["std"] }\nmd5 = "0.8"\n'
    )
    target = ROOT / "target" / "plugin-adapter"
    env = {**os.environ, "CARGO_TARGET_DIR": str(target), "CARGO_BUILD_JOBS": "6"}
    subprocess.run(
        ["cargo", "build", "--manifest-path", str(manifest)], env=env, check=True
    )
    return shlex.quote(str(target / "debug" / "superbean-plugin-adapter"))


PROBES = r"""
pub fn probes() -> String {
    use shared::*;
    use std::fmt::Write;
    let mut out=String::new();
    write!(out,"{:?}",resolve("beancount.plugins.auto",None)).unwrap();
    for (module,config) in [
        ("missing",""),("auto",""),("check_average_cost",""),("commodity_attr","{}"),
        ("commodity_attr","dict()"),("onecommodity","(?<=^)Income:"),
        ("check_commodity",r"{'Assets':r'(USD)\1'}")
    ] {
        let name=format!("beancount.plugins.{module}");
        let resolved = resolve(&name,Some(config));
        write!(out,"{resolved:?}").unwrap();
        if let Some(run)=lookup(&name){write!(out,"{:?}",run(vec![],&mut Options::default(),Some(config))).unwrap();}
    }
    for value in [
        Value::Number("1".parse().unwrap()),Value::Account("Assets:A".into()),Value::Currency("USD".into()),
        Value::Amount(Amount{number:"1".parse().unwrap(),currency:"USD".into()}),
        Value::Date(Date::new(2000,1,1).unwrap()),Value::Bool(false),Value::Bool(true),Value::Null,
        Value::Tuple(vec![Value::Null]),Value::Tuple(vec![]),Value::List(vec![]),
        Value::Dict(Metadata::default()),Value::Opaque{handle:1,text:"test".into()},
        Value::String("a'b\r\n\t\x01\\".into()),
    ] {
        write!(out,"{} {} {}",truthy(&value),noduplicates::value(&value),commodity_attr::metadata_text(&value)).unwrap();
        for text in ["0j","1","False","'USD'","'Assets:A'","(None,)","None"] {
            write!(out,"{}",parse_config(text).unwrap().matches(&value)).unwrap();
        }
    }
    for config in [
        "_1","1_","1,","1,2","1+2j","1-2j","1+2","1+x","1e-2","0j",r"b'\x41'", "[] # hi","{[]}","()","(+1)","set()", "b'a' 'b'", "r!", "b'é'", "'''a'b'''","'a\nb'",
        r"r'\a'", "'\\\n'", r"'\\\a\b\t\n\v\f\r\x41\u0041\U00000041\12\z'",r"'\N{SPACE}'",
        "[1,]","{[]:1}","{1:1,1:2,}","{1:2 3}","{1:2,3}","0xF","-1.5",
        "{'kind':{'cash':True}, 'filename':None,'lineno':None,1:None}",
        "...","2j","b'x'","True","False","None","(1,)","1e310","1.7976931348623159e308","1.1e308","0.1",
        &"[".repeat(205),
    ] {
        let parsed=parse_config(config);
        write!(out,"{parsed:?}").unwrap();
        if let Ok(item)=parsed {write!(out,"{} {}",item.text(),item.hashable()).unwrap();}
    }
    for pattern in [
        "a{,2}", "a{2,}", "a{", "[a]", "(?=a)", "a)", "a|b", "(?:a)", "(?i:a)", "(?-i:a)", r"\A\Z", "*", "a+", "a?", "a{3,2}",
        "a{2}", "a{1,3}?",r"\D",r"\W",r"\S",r"\n",r"\r",r"\t",r"\.",r"[\w-]","[z-a]","[x-]",
        "$",".","a{2,4}","a{1,3}b", &"(".repeat(130),
    ] {
        match AccountRegex::new(pattern) {
            Ok(re)=>for text in ["","a","aa","_","\n","aab","12"," "] {write!(out,"{}",re.is_match(text)).unwrap();},
            Err(e)=>out.push_str(&e),
        }
    }
    let mut meta=Metadata::default();
    meta.insert(MetaSite::Directive,"tag",Value::Null).unwrap();
    let mut limits=Metadata::default();
    for (name,n) in [("ABC","0"),("USD","1")] {
        limits.insert(MetaSite::Directive,name,Value::Number(n.parse().unwrap())).unwrap();
    }
    meta.insert(MetaSite::Directive,"__tolerances__",Value::Dict(limits)).unwrap();
    let mut diff=Inventory::default();
    diff.add_amount(Amount{number:"1".parse().unwrap(),currency:"USD".into()},None).unwrap();
    write!(out,"{:?}",sellgains::too_large(&diff,&meta)).unwrap();
    let mut inv=Inventory::default();
    for c in ["EUR","USD","XYZ"] {
        inv.add_amount(Amount{number:"1".parse().unwrap(),currency:c.into()},None).unwrap();
    }
    out.push_str(&sellgains::format_inventory(&inv));
    out
}
"""


def mutate(corpus):
    """Build a Rust copy with one active mutation per replay.

    Flip comparisons and inject a failure at each branch, default and entry.
    Replay only reached sites, stopping at their first observable difference.
    Probe private helpers for worker values that ledger text cannot express.

    uv run --with tree-sitter --with tree-sitter-rust python gen_plugins.py --mutations DIR"""
    import shutil

    import tree_sitter_rust
    from tree_sitter import Language, Parser

    parser = Parser(Language(tree_sitter_rust.language()))
    sites = {}
    price_arms = set()
    work = ROOT / "target/plugins2"
    work.mkdir(exist_ok=True, parents=True)
    if not any(corpus.glob("*.bean")):
        raise ValueError("generate the corpus with --output first")
    with TemporaryDirectory(dir=work) as tmp:
        tmp = Path(tmp)
        for name in ("Cargo.toml", "Cargo.lock"):
            shutil.copy(ROOT / name, tmp)
        shutil.copytree(
            ROOT / "crates",
            tmp / "crates",
            ignore=shutil.ignore_patterns("target", ".venv", "__pycache__"),
        )
        plugins = tmp / "crates/engine/src/plugins"

        def instrument(path):
            # Force eager fallback arguments only on the path that uses them.
            data = path.read_bytes()
            for eager, lazy in [
                (b"unwrap_or", b"unwrap_or_else"),
                (b"or_insert", b"or_insert_with"),
                (b"map_or", b"map_or_else"),
            ]:
                data = data.replace(b"." + eager + b"(", b"." + lazy + b"(|| ")
            edits = {}

            def wrap(node, kind):
                index = len(sites) + 1
                sites[index] = (
                    f"{path.stem}:{node.start_point.row + 1} {kind} {node.text.decode().strip()[:48].splitlines()[0]}"
                )
                hit = f"crate::plugins::mutant({index})"
                if kind == "invert":
                    left, right = f"({hit} ^ (", "))"
                else:
                    left, right = f"{{assert!(!{hit}); ", "}"
                edits.setdefault(node.start_byte, []).append(left)
                edits.setdefault(node.end_byte, []).insert(0, right)

            def visit(n):
                field = n.child_by_field_name
                if (
                    n.type == "function_item"
                    and field("name").text == b"check_scenarios"
                ):
                    return
                if n.type == "binary_expression" and field("operator").text in (
                    b"==",
                    b"!=",
                    b"<",
                    b">",
                    b"<=",
                    b">=",
                ):
                    wrap(n, "invert")
                if n.type == "let_declaration" and field("alternative"):
                    wrap(field("alternative"), "else")
                if n.type == "match_arm":
                    wrap(field("value"), "arm")
                    if path.stem == "noduplicates" and field("pattern").text.startswith(
                        b"Entry::Price"
                    ):
                        price_arms.add(len(sites))
                if n.type == "block" and n.parent.type in (
                    "if_expression",
                    "else_clause",
                    "while_expression",
                    "for_expression",
                ):
                    wrap(n, "branch")
                if n.type == "function_item" and field("name").text == b"run":
                    wrap(field("body"), "entry")
                if n.type == "call_expression":
                    method = field("function").text.split(b".")[-1]
                    if method in (
                        b"or_insert",
                        b"unwrap_or",
                        b"map_or",
                        b"map_or_else",
                        b"or_insert_with",
                        b"unwrap_or_else",
                    ):
                        arg = field("arguments").named_children[0]
                        wrap(
                            arg.child_by_field_name("body")
                            if arg.type == "closure_expression"
                            else arg,
                            "default",
                        )
                    if method in (
                        b"or_default",
                        b"unwrap_or_default",
                    ) or method.endswith(b"::default"):
                        wrap(n, "default")
                for child in n.named_children:
                    visit(child)

            visit(
                parser.parse(
                    data.split(b"#[cfg(test)]\nmod tests")[0].split(b"#[test]")[0]
                ).root_node
            )
            for pos in sorted(edits, reverse=True):
                data = data[:pos] + "".join(edits[pos]).encode() + data[pos:]
            if path.stem == "shared":
                data = data.replace(
                    b"#[derive(PartialEq)]", b"#[derive(Debug,PartialEq)]"
                )
            for func in ("metadata_text", "value", "format_inventory", "too_large"):
                if path.stem in ("commodity_attr", "noduplicates", "sellgains"):
                    data = data.replace(
                        f"fn {func}(".encode(), f"pub(super) fn {func}(".encode()
                    )
            path.write_bytes(data)

        for path in sorted(plugins.glob("*.rs")):
            instrument(path)
        (work / "sites.json").write_text(json.dumps(sites, indent=2))
        with (plugins / "mod.rs").open("a") as f:
            f.write(
                PROBES
                + """
use std::sync::atomic::{AtomicUsize, Ordering};
pub static ACTIVE: AtomicUsize = AtomicUsize::new(0);
pub static REACHED: std::sync::Mutex<BTreeSet<usize>> = std::sync::Mutex::new(BTreeSet::new());
fn mutant(id: usize) -> bool {
    let active = ACTIVE.load(Ordering::Relaxed);
    if active == 0 { REACHED.lock().unwrap().insert(id); }
    // A flipped termination condition can otherwise hang the suite.
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    if active == 0 {CALLS.store(0,Ordering::Relaxed);}
    if active == id {assert!(CALLS.fetch_add(1,Ordering::Relaxed)<100000);}
    active == id
}
"""
            )
        main = tmp / "crates/conformance/src/main.rs"
        src = main.read_text()
        main.write_text(
            src[: src.index("fn main()")]
            + """
fn main() {
    use superbean_engine::plugins::{ACTIVE, REACHED};
    use std::sync::atomic::Ordering;
    let mut killed = std::collections::BTreeSet::new();
    let mut covered = killed.clone();
    std::panic::set_hook(Box::new(|_| {}));
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let run = || if line=="probes" {json!(superbean_engine::plugins::probes())} else {respond(serde_json::from_str(&line).unwrap(), None).unwrap()};
        ACTIVE.store(0, Ordering::Relaxed);
        let control = run();
        let reached = std::mem::take(&mut *REACHED.lock().unwrap());
        for id in reached {
            covered.insert(id);
            if killed.contains(&id) {continue;}
            ACTIVE.store(id, Ordering::Relaxed);
            if std::panic::catch_unwind(run).ok().as_ref() != Some(&control) {
                killed.insert(id);
                println!("{} {}",id,line);
            }
        }
    }
    println!("covered {}",serde_json::to_string(&covered).unwrap());
}
"""
            + src[src.index("struct Disk;") :]
        )
        env = dict(
            os.environ, CARGO_TARGET_DIR=str(work / "mutbuild"), CARGO_BUILD_JOBS="4"
        )
        subprocess.run(
            ["cargo", "build", "--locked", "--bin", "superbean-conformance"],
            cwd=tmp,
            env=env,
            check=True,
        )
        files = (
            list(boundary_ledgers(tmp))
            + sorted((ROOT / "tests/ledgers/plugins").glob("*.bean"))
            + sorted(corpus.resolve().glob("*.bean"))
        )
        requests = "".join(
            dump({"file": str(p), "mode": "load", "queries": []}) + "\n" for p in files
        )
        result = subprocess.run(
            [work / "mutbuild/debug/superbean-conformance"],
            input="probes\n" + requests,
            capture_output=True,
            text=True,
            check=True,
        )
        (work / "kills.txt").write_text(result.stdout)
        *kills, last = result.stdout.splitlines()
        covered = set(json.loads(last.removeprefix("covered ")))
        alive = sites.keys() - {int(k.split()[0]) for k in kills}
        print(len(files), len(sites), len(kills), len(alive))
        for i in sorted(alive):
            print(i, "survived" if i in covered else "unreached", sites[i])
        # noduplicates excludes prices before either call to entry_repr.
        equivalent = price_arms - covered
        print("Equivalent (Price excluded before entry_repr):", sorted(equivalent))
        return bool(alive - equivalent)


def boundary_ledgers(directory):
    templates = read_templates()
    cases = [
        ("commodity_attr", "{'kind':b'A'}", "2000-01-01 commodity USD\n  kind: 65"),
        (
            "noduplicates",
            None,
            "2000-01-01 price ABC 1 USD\n2000-01-01 price ABC 1 USD",
        ),
        ("close_tree", None, "2000-01-02 close Assets:A"),
        ("auto_accounts", None, "2000-01-02 pad Assets:A Equity:B"),
        ("leafonly", None, '2000-01-01 open Assets:A:B\n2000-01-02 note Assets:A "t"'),
        ("currency_accounts", "Equity:1-A", templates["currency_accounts"][0]),
        (
            "commodity_attr",
            "{'kind':{'cash':True},'filename':None,'lineno':None,1:None}",
            templates["commodity_attr"][0],
        ),
        (
            "onecommodity",
            None,
            templates["onecommodity"][1]
            .replace("open Assets:A", "open Assets:A USD,EUR")
            .replace("open Equity:B", "open Equity:B\n  onecommodity: FALSE"),
        ),
        (
            "noduplicates",
            None,
            """2000-01-01 open Assets:A "STRICT"
2000-01-01 open Assets:B "STRICT_WITH_SIZE"
2000-01-01 open Assets:C "LIFO"
2000-01-01 open Assets:D "HIFO"
2000-01-02 pad Assets:B Assets:A
2000-01-02 document Assets:A "test.pdf" #test
2000-01-02 event "location" "office"
2000-01-02 price ABC 2 USD
2000-01-02 query "name" "SELECT 1"
2000-01-02 custom "type" 1 USD FALSE""",
        ),
    ]
    for price in ["1.001", "3.00"]:
        cases.append(
            (
                "sellgains",
                None,
                templates["sellgains"][1]
                .replace("3 USD", price + " USD")
                .replace("  Equity:B\n", "  Equity:B  -2.00 USD\n", 1)
                .rstrip()
                + "  1.00 USD",
            )
        )
    for i, (module, config, body) in enumerate(cases):
        file = directory / f"boundary-{i}.bean"
        arg = " " + json.dumps(config) if config else ""
        file.write_text(f'plugin "beancount.plugins.{module}"{arg}\n{body}\n')
        yield file


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument(
        "--mutations",
        type=Path,
        help="mutate a Rust copy against a generated corpus directory",
    )
    cli.add_argument("--seed", type=int, default=42)
    cli.add_argument("--count", type=int, default=1000)
    cli.add_argument("--combinations", type=int, default=5000)
    cli.add_argument("--plugin", choices=PLUGINS, action="append")
    cli.add_argument("--candidate")
    cli.add_argument(
        "--plugin-adapter",
        action="store_true",
        help="compare only the explicit plugin stage, with baseline-booked inputs",
    )
    cli.add_argument(
        "--mutate-drop-directive",
        help="remove generated directives of this type to test the comparator",
    )
    cli.add_argument("--output", type=Path)
    cli.add_argument("--jobs", type=int, choices=range(1, 5), default=4)
    args = cli.parse_args()
    if args.mutations:
        return int(mutate(args.mutations))
    selected = tuple(dict.fromkeys(args.plugin or PLUGINS))
    if args.count < 0 or args.combinations < 0 or not args.count + args.combinations:
        cli.error("provide nonnegative counts and at least one ledger")
    if args.combinations and len(selected) < 2:
        cli.error("combinations need two plugins")
    if (args.candidate or args.plugin_adapter) and args.mutate_drop_directive:
        cli.error("mutation and candidate are mutually exclusive")
    output = (
        nullcontext(args.output)
        if args.output
        else TemporaryDirectory(prefix="superbean-plugins-")
    )
    with output as directory:
        directory = Path(directory).resolve()
        directory.mkdir(parents=True, exist_ok=True)
        if args.plugin_adapter and not args.candidate:
            with TemporaryDirectory(prefix="superbean-adapter-") as build_directory:
                args.candidate = build_adapter(Path(build_directory))
        tasks = list(
            generate(directory, args.seed, args.count, args.combinations, selected)
        )
        batches = [tasks[i : i + 128] for i in range(0, len(tasks), 128)]
        totals = {}
        first_diff = {}
        with ProcessPoolExecutor(args.jobs) as pool:
            for results in pool.map(
                batch,
                batches,
                repeat(args.candidate),
                repeat(args.mutate_drop_directive),
                repeat(args.plugin_adapter),
            ):
                for group, counts, diff in results:
                    totals.setdefault(group, Counter()).update(counts)
                    if diff:
                        totals[group]["differences"] += 1
                        first_diff.setdefault(group, diff)
        print(
            dump(
                {
                    "comparison": args.candidate or args.mutate_drop_directive,
                    "groups": totals,
                }
            )
        )
        for diff in first_diff.values():
            print(diff)
        return int(bool(first_diff))


if __name__ == "__main__":
    raise SystemExit(main())
