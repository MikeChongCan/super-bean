import datetime
import pickle
import unittest

from beancount.core import compare, data


class Objects(unittest.TestCase):
    def test_py_1_close_identity(self):
        e = data.Close(data.new_metadata("x", 1), datetime.date(2022, 1, 1), "Assets:A")
        self.assertEqual(compare.hash_entry(e), "1b6959c00b4685066c014a53e58ddc81")
        for line in [1, 4]:
            e.meta["lineno"] = line
            self.assertEqual(
                compare.hash_entry(e, True), "211e79d585c6720dad58b13f4dff0493"
            )
            self.assertEqual(
                compare.hash_entry(e._replace(account="Assets:B"), True),
                "d44556f03cebad65c51adac9c8df3f0f",
            )
            self.assertEqual(pickle.loads(pickle.dumps(e)), e)


class PluginContract(unittest.TestCase):
    def test_builtin_plugins(self):
        from importlib import import_module

        from beancount import _bridge
        from beancount.parser.options import OPTIONS_DEFAULTS

        for name in [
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
        ]:
            mod = import_module("beancount.plugins." + name)
            for f in mod.__plugins__:
                fn = getattr(mod, f) if isinstance(f, str) else f
                config = (
                    ["{}"] if name in ("commodity_attr", "currency_accounts") else []
                )
                with self.subTest(name=name, function=fn.__name__):
                    if fn.__module__ in {
                        "beancount.plugins.check_average_cost",
                        "beancount.plugins.check_commodity",
                        "beancount.plugins.commodity_attr",
                        "beancount.plugins.onecommodity",
                    }:
                        self.assertEqual(fn([], OPTIONS_DEFAULTS, *config), ([], []))
                    else:
                        with self.assertRaisesRegex(
                            _bridge.Disconnected,
                            "bridge not connected: " + fn.__module__ + "." + fn.__name__,
                        ):
                            fn([], OPTIONS_DEFAULTS, *config)

    def test_grouped_postings(self):
        from beancount import Amount, D
        from beancount.plugins import check_commodity
        from beancount.plugins import currency_accounts as ca

        entry = data.Transaction(
            {},
            datetime.date(2025, 1, 1),
            "*",
            None,
            "sale",
            frozenset(),
            frozenset(),
            [],
        )
        a = data.create_simple_posting(entry, "Assets:X", -5, "CAD")
        entry.postings[0] = a._replace(price=Amount(D(2), "USD"))
        data.create_simple_posting(entry, "Assets:Y", 10, "USD")
        groups, priced = ca.group_postings_by_weight_currency(entry)
        self.assertTrue(priced)
        opened = set()
        postings = ca.get_neutralizing_postings(groups, "Equity:T", opened)
        self.assertEqual([p.units.number for p in postings], [-5, 5, 10, -10])
        self.assertEqual(opened, {"Equity:T:CAD", "Equity:T:USD"})
        self.assertEqual(
            check_commodity.get_commodity_map_ex([entry]),
            ({("Assets:X", "CAD"), ("Assets:X", "USD"), ("Assets:Y", "USD")}, {}),
        )

    def test_bridge(self):
        from beancount import loader
        from beancount.parser import booking, booking_full, parser

        for fn, args in [
            (loader.load_file, ("ledger.bean",)),
            (parser.parse_string, ("text",)),
            (booking.book, ([], {})),
            (booking_full.book, ([], {}, {})),
        ]:
            with self.assertRaisesRegex(RuntimeError, "bridge not connected"):
                fn(*args)
        with self.assertRaisesRegex(
            NotImplementedError,
            "^beancount.parser.booking.validate_missing_eliminated$",
        ):
            booking.validate_missing_eliminated([], {})


class Compatibility(unittest.TestCase):
    def test_tolerance_pickle(self):
        from beancount.utils.defdict import ImmutableDictWithDefault

        values = ImmutableDictWithDefault()
        values.__setstate__((data.D("0.01"), [("JPY", data.D("0.5"))]))
        restored = pickle.loads(pickle.dumps(values))
        self.assertEqual(restored["JPY"], data.D("0.5"))
        self.assertEqual(restored["USD"], data.D("0.01"))
        self.assertNotIn("USD", restored)

    def test_plugin_metadata(self):
        from beancount.core import getters

        d = datetime.date(2024, 1, 1)
        t = data.Transaction(
            data.new_metadata(None, None), d, "*", None, None, set(), set(), []
        )
        data.create_simple_posting(t, "Assets:A", None, None)
        data.sanity_check_types(t)
        with self.assertRaises(AssertionError):
            data.sanity_check_types(t._replace(meta={}))
        self.assertEqual(
            getters.get_values_meta({"unused": None}, "tag", default="none"),
            {"unused": "none"},
        )
        self.assertEqual(
            getters.get_min_max_dates([t._replace(date=d.replace(day=2)), t]),
            (d.replace(day=2), d),
        )
