"""Pipe into cargo test -p superbean-regex --release differential -- --ignored."""
import argparse
import json
import random
import re
import warnings


def result(pattern, text, flags, template):
    def groups(m):
        return [m.group(), *m.groups()] if m else None

    try:
        rx = re.compile(pattern, flags)
        search = rx.search(text)
        return [
            groups(rx.match(text)),
            groups(search),
            None if search is None else search.groupdict(),
            rx.findall(text),
            rx.sub(template, text),
        ]
    except (re.PatternError, ValueError, OverflowError, IndexError) as exc:
        return type(exc).__name__


def cases(seed):
    rng = random.Random(seed)
    pick = rng.choice
    quantifiers = ["*", "+", "?", "{0}", "{1}", "{1,1}", "{2,}", "{,}", "{,2}", "{1,3}"]
    for q in quantifiers:
        for mode in ["", "?", "+"]:
            yield f"(a{q}{mode})a", "aaa", 0, r"<\1>"
    for name in [
        "HYPHEN-MINUS", "latin small letter a", "LF", "line feed", "ALERT", "BELL",
        "CJK UNIFIED IDEOGRAPH-4E00", "HANGUL SYLLABLE GA", "hangul syllable ga",
        "cjk unified ideograph-4e00", " LF", "LF ", "HYPHEN MINUS", "-a", "a-", "-",
    ]:
        yield rf"\N{{{name}}}", "-a\n\a🔔一가", 0, "x"
    atoms = [
        "a", "b", "i", "À", "é", "İ", "ß", "K", "ſ", "ı", "Σ", "µ", "€", "-", ".",
        r"\w", r"\W", r"\s", r"\S", r"\d", r"\D", r"\t", r"\r", r"\n", r"\f", r"\a",
        r"\v", r"\é", r"\€", r"\ ", r"\#", r"\\", r"\x41", r"\u00e9", r"\U00000041",
        r"\N{EURO SIGN}", r"\074", r"\0", "[--]", "[a-z--]", "[a-z--m]", "[ ]",
        "[#]", "[]a-]", "[A-Z]", "[a-z]", "[^A-Z]", "[^a-z_]", r"[\d\W]", r"[\b]",
        "[&~|[]", "(a)", "(?:a|b)", "(a|ab)", "(?>a|ab)", "(?:)", "(?=a)", "(?!b)",
        "(?<=a)", "(?<!b)", "(?i:a)", "(?-i:A)", r"(?a:\w+)", r"(?u:\w+)", "(?s:.)",
        "(?x: a  [ #] # tail\n)", "(?#note)a", "(?P<ñ>b?)", "(a?)", "(|a)", "(a?b?)",
    ]
    invalid = [
        "[", "(", ")", "(?i-i:a)", "(?au)", "(?-i)", "(?a)(?u)", "(?L)", "a(?i)",
        "[z-a]", "[a--b]", r"[\w-a]", r"\x{41}", r"\u32", r"\p{L}", r"\g", "\\", r"\8",
        r"(\1)", "(?P<1>a)", r"\400", r"\N{bogus}", "(?<=a+)", "(?<=ab|c)", "a?++",
        "a{4,2}", "a{4294967295}", "(?(2)a|b)", "(?P=no)", "(?P<n>a)(?P<n>b)",
    ]
    boundary = ["", "^", "$", r"\A", r"\Z", r"\z", r"\b", r"\B"]
    flags = ["", "(?a)", "(?u)", "(?i)", "(?m)", "(?s)", "(?x)", "(?ax)", "(?iu)", "(?im)"]
    text = list("aaabBiİıſsSßẞΣςσµμKkÁéñ€123١²_中🎈 #\t\n\r\x1c\u0301\u200c\u00a0-\x08")
    while True:
        mode = rng.randrange(10)
        if mode == 0:
            pattern = pick(invalid)
        elif mode < 3:
            pattern = pick([
                r"(a|b)\1", r"(?P<n>.)b?(?P=n)", r"(.)?\1", r"(.)(?<=\1)a",
                "(a)?(?(1)b|a)", "(?P<n>a)?(?(n)a)", r"(?=(a))\1", r"(?i)(.)\1",
                "(?=a)|a", "(?>a*)a", "(?<=ab|aa).", "a #comment\n?", "(?x)[# ]",
            ])
        else:
            pattern = pick(boundary) if rng.randrange(2) else ""
            for _ in range(rng.randint(1, 3)):
                pattern += pick(atoms)
                if rng.randrange(2):
                    pattern += pick(quantifiers) + pick(["", "?", "+"])
                if rng.randrange(6) == 0:
                    pattern += "|"
            if rng.randrange(2):
                pattern += pick(boundary)
        pattern = pick(flags) + pattern
        subject = "".join(rng.choices(text, k=rng.randrange(15)))
        subject += pick(["", "a", "aba", "aab", "abc\n", "\n", "iİ", "sſ", "ßẞ", ""])
        template = pick(["-", "", r"\g<0>", r"[\g<0>]", r"\t", r"\000", r"\€"])
        if "(" in pattern and rng.randrange(6) == 0:
            template = pick([r"\1", r"\g<n>", r"\g<foo-bar>", r"\g<99999999999999999999999>", r"\q"])
        yield pattern, subject, pick([0, re.I]), template


if __name__ == "__main__":
    warnings.simplefilter("ignore", FutureWarning)
    parser = argparse.ArgumentParser()
    parser.add_argument("seed", type=int)
    parser.add_argument("--count", type=int, default=200_000)
    args = parser.parse_args()
    samples = cases(args.seed)
    for _ in range(args.count):
        p, s, f, t = next(samples)
        print(json.dumps([p, s, bool(f), t, result(p, s, f, t)], ensure_ascii=False))
