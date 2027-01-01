import re
import subprocess
import sys
from pathlib import Path

from baseline import export
from catalog import catalog
from compare import normalized
from generate import generate
from snapshots import ROOT, queries

HERE = Path(__file__).parent
SPEC = (ROOT.parent / "docs/SPEC.md").read_text()


# These rules say what happens to a ledger that already has an error.
RULES_ABOUT_ERRORS = {"BAL-4", "PIPE-10", "PIPE-11"}


def test_rule_pairs():
    ids = re.findall(r"^\| ([A-Z]+-\d+) \|", SPEC, re.M)
    assert ids and len(set(ids)) == len(ids)
    for rule in ids:
        for case in ("good", "bad"):
            (f,) = (ROOT / "ledgers").glob(f"*/{rule}-{case}.bean")
            # A parser rule is judged on the parser only, not on later validation.
            parser_only = f.parent.name in ("syntax", "format")
            r = export(f, "parse" if parser_only else "load", queries(f))
            if case == "good":
                # DIR-13 enables an accepted option that always reports its deprecation.
                errors = [e for e in r["errors"] if e["class"] != "DeprecatedError"]
                assert rule in RULES_ABOUT_ERRORS or not errors, f
                assert all("error" not in q for q in r["queries"]), f
            elif f.parent.name == "bql":
                assert all("error" in q for q in r["queries"]), f


def test_catalog():
    assert "\n".join(catalog()) in SPEC


def test_plugins():
    files = list((ROOT / "ledgers/external").glob("*.bean"))
    assert len(files) == 10
    for f in files:
        errors = export(f)["errors"]
        assert [e["class"] for e in errors] == (
            ["CompareError"] if f.stem == "noduplicates_extended" else []
        )


def test_layers(tmp_path):
    f = tmp_path / "main.bean"
    f.write_text('2000-01-01 * "x"\n  Assets:A  2.00 USD\n  Equity:B\n')
    parsed = export(f, "parse")["directives"][0]
    assert parsed["postings"][1]["units"] == {"missing": True}
    assert parsed["meta"] == [["filename", "main.bean"], ["lineno", "1"]]
    assert export(f, "book")["balances"]["Equity:B"][0]["units"]["number"] == "-2.00"
    r = export(f, queries=["select filename, lineno from #postings"])
    assert r["queries"][0]["rows"] == [["main.bean", "2"], ["main.bean", "3"]]
    assert len(r["errors"]) == 2


def test_random(tmp_path):
    text, counts = generate(42, 3)
    assert (text, counts) == generate(42, 3)
    assert text != generate(43, 3)[0]
    assert counts["lots"] == 6 and min(counts.values()) == 3
    f = tmp_path / "random.bean"
    f.write_text(text)
    assert [e["class"] for e in export(f)["errors"]] == ["AmbiguousMatchError"] * 3


def test_syntax_and_messages():
    def result(cls, msg):
        return dict(
            errors=[dict(file="a", line="2", message=msg, **{"class": cls})], queries=[]
        )

    assert (
        normalized(result("LexerError", "x"))
        == normalized(result("ParserSyntaxError", "y"))
        == ["a", "2"]
    )
    assert normalized(result("BalanceError", "x")) == normalized(
        result("BalanceError", "y")
    )


def test_multisets():
    def rows(xs, ordered=False):
        return normalized(dict(errors=[], queries=[dict(ordered=ordered, rows=xs)]))

    assert rows([1, 2, 1]) == rows([2, 1, 1]) != rows([1, 2])
    assert rows([1, 2], True) != rows([2, 1], True)


def test_difference(tmp_path):
    f = tmp_path / "wrong.py"
    f.write_text(
        'import sys\nfor line in sys.stdin: print(\'{"errors":[],"queries":[]}\',flush=True)'
    )
    r = subprocess.run(
        [
            sys.executable,
            "compare.py",
            f'"{sys.executable}" "{f}"',
            ROOT / "ledgers/syntax/DIR-1-good.bean",
        ],
        cwd=HERE,
        capture_output=True,
        text=True,
    )
    assert r.returncode == 1 and "candidate" in r.stdout and "directives" in r.stdout


def test_candidate_error(tmp_path):
    f = tmp_path / "unsupported.py"
    f.write_text(
        "import sys\n"
        "for line in sys.stdin:\n"
        "    print('{\"error\":\"BQL is unsupported by the ledger comparison binary\"}', flush=True)\n"
    )
    result = subprocess.run(
        [
            sys.executable,
            "compare.py",
            f'"{sys.executable}" "{f}"',
            ROOT / "ledgers/bql/BQL-1-good.bean",
            "-q",
            "select account",
        ],
        cwd=HERE,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 2
    assert (
        "BQL-1-good.bean: BQL is unsupported by the ledger comparison binary"
        in result.stderr
    )
    assert "Traceback" not in result.stderr
