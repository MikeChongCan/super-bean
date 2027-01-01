use superbean_query::{Output, execute};
use superbean_types::{Date, Directive, Options};

const BQL_1: &str = include_str!("../../../tests/ledgers/bql/BQL-1-good.bean");
const BQL_12: &str = include_str!("../../../tests/ledgers/bql/BQL-12-good.bean");
const BQL_13: &str = include_str!("../../../tests/ledgers/bql/BQL-13-good.bean");

fn load(text: &str) -> (Vec<Directive>, Options) {
    let mut parsed = superbean_syntax::parse("<ledger>", text.as_bytes(), Default::default());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    parsed
        .directives
        .sort_by_key(|directive| directive.sort_key());
    let mut booked = superbean_booking::book(&parsed.directives, &parsed.options);
    assert!(booked.diagnostics.is_empty(), "{:?}", booked.diagnostics);
    booked.directives.sort_by_key(Directive::sort_key);
    (booked.directives, parsed.options)
}

fn query(sql: &str, ledger: &(Vec<Directive>, Options)) -> Output {
    execute(sql, &ledger.0, &ledger.1, Date::new(2020, 1, 1).unwrap()).unwrap()
}

fn assert_cli_output(
    sql: &str,
    ledger: &(Vec<Directive>, Options),
    expected_text: &str,
    expected_csv: &str,
) {
    let output = query(sql, ledger);
    assert_eq!(output.text(&ledger.1.dcontext), expected_text, "{sql} text");
    assert_eq!(output.csv(&ledger.1.dcontext), expected_csv, "{sql} CSV");
}

#[test]
fn bql_12_journal_and_balances_align_inventory_slots() {
    let ledger = load(BQL_12);
    assert_cli_output(
        "JOURNAL",
        &ledger,
        concat!(
            "   date     f  MAXWI  MAXWIDTH(     account             position                     balance            \n",
            "----------  -  -----  ---------  --------------  ----------------------  -------------------------------\n",
            "2000-01-02  *  Payee  narration  Assets:Stock     2.0   XYZ { 1.23 USD}              2.0 XYZ { 1.23 USD}\n",
            "2000-01-02  *  Payee  narration  Assets:Cash     -1.23  USD              -1.23 USD   2.0 XYZ { 1.23 USD}\n",
            "2000-01-02  *  Payee  narration  Assets:Cash     -1.23  USD              -2.46 USD   2.0 XYZ { 1.23 USD}\n",
            "2000-01-02  *  Payee  narration  Expenses:Fee     0.000 CAD              -2.46 USD   2.0 XYZ { 1.23 USD}\n",
            "2000-01-03  !                    Assets:Cash      1.20  USD              -1.26 USD   2.0 XYZ { 1.23 USD}\n",
            "2000-01-03  !                    Equity:Opening  -1.20  USD              -2.46 USD   2.0 XYZ { 1.23 USD}\n",
        ),
        concat!(
            "date,flag,\"MAXWIDTH(payee, 48)\",\"MAXWIDTH(narration, 80)\",account,position,balance\r\n",
            "2000-01-02,*,Payee,narration,Assets:Stock, 2.0   XYZ { 1.23 USD},\"         , 2.0 XYZ { 1.23 USD}\"\r\n",
            "2000-01-02,*,Payee,narration,Assets:Cash,-1.23  USD            ,\"-1.23 USD, 2.0 XYZ { 1.23 USD}\"\r\n",
            "2000-01-02,*,Payee,narration,Assets:Cash,-1.23  USD            ,\"-2.46 USD, 2.0 XYZ { 1.23 USD}\"\r\n",
            "2000-01-02,*,Payee,narration,Expenses:Fee, 0.000 CAD            ,\"-2.46 USD, 2.0 XYZ { 1.23 USD}\"\r\n",
            "2000-01-03,!,,,Assets:Cash, 1.20  USD            ,\"-1.26 USD, 2.0 XYZ { 1.23 USD}\"\r\n",
            "2000-01-03,!,,,Equity:Opening,-1.20  USD            ,\"-2.46 USD, 2.0 XYZ { 1.23 USD}\"\r\n",
        ),
    );
    assert_cli_output(
        "BALANCES",
        &ledger,
        concat!(
            "   account              SUM((position))        \n",
            "--------------  -------------------------------\n",
            "Assets:Cash     -1.26 USD                      \n",
            "Assets:Stock                2.0 XYZ { 1.23 USD}\n",
            "Equity:Opening  -1.20 USD                      \n",
            "Expenses:Fee                                   \n",
        ),
        concat!(
            "account,SUM((position))\r\n",
            "Assets:Cash,\"-1.26 USD,                    \"\r\n",
            "Assets:Stock,\"         , 2.0 XYZ { 1.23 USD}\"\r\n",
            "Equity:Opening,\"-1.20 USD,                    \"\r\n",
            "Expenses:Fee,\"         ,                    \"\r\n",
        ),
    );
}

#[test]
fn bql_12_grouped_inventory_uses_currency_precision() {
    let ledger = load(BQL_12);
    assert_cli_output(
        "SELECT flag, sum(position) as position, sum(weight) as weight, count(*) AS count GROUP BY 1 ORDER BY 1",
        &ledger,
        concat!(
            "f              position             w  c\n",
            "-  -------------------------------  -  -\n",
            "!                                      2\n",
            "*  -2.46 USD   2.0 XYZ { 1.23 USD}     4\n",
        ),
        concat!(
            "flag,position,weight,count\r\n",
            "!,\"         ,                    \",,2\r\n",
            "*,\"-2.46 USD, 2.0 XYZ { 1.23 USD}\",,4\r\n",
        ),
    );
    let ledger = load(BQL_13);
    assert_cli_output(
        "SELECT account, sum(position) AS lots GROUP BY 1 ORDER BY 1",
        &ledger,
        concat!(
            "account           lots       \n",
            "--------  -------------------\n",
            "Assets:A   4.00 EUR   3.0 USD\n",
            "Income:B  -4.00 EUR  -3.0 USD\n",
        ),
        concat!(
            "account,lots\r\n",
            "Assets:A,\" 4.00 EUR, 3.0 USD\"\r\n",
            "Income:B,\"-4.00 EUR,-3.0 USD\"\r\n",
        ),
    );
}

#[test]
fn bql_12_renders_amount_position_cost_date_integer_and_null() {
    let ledger = load(BQL_12);
    assert_cli_output(
        "select price, position, position.cost AS cost, cost_date, lineno, cost_label, payee, TRUE AS long_flag order by lineno",
        &ledger,
        concat!(
            "  price           position                     cost              cost_date   li  cos  payee  long\n",
            "---------  ----------------------  ----------------------------  ----------  --  ---  -----  ----\n",
            " 2.34 USD   2.0   XYZ { 1.23 USD}   1.23 USD, 2000-01-02, \"lot\"  2000-01-02  11  lot  Payee  TRUE\n",
            "           -1.23  USD                                                        13       Payee  TRUE\n",
            "           -1.23  USD                                                        14       Payee  TRUE\n",
            "            0.000 CAD                                                        15       Payee  TRUE\n",
            "            1.20  USD                                                        17              TRUE\n",
            "           -1.20  USD                                                        18              TRUE\n",
        ),
        concat!(
            "price,position,cost,cost_date,lineno,cost_label,payee,long_flag\r\n",
            " 2.34 USD, 2.0   XYZ { 1.23 USD},\" 1.23 USD, 2000-01-02, \"\"lot\"\"\",2000-01-02,11,lot,Payee,TRUE\r\n",
            ",-1.23  USD            ,,,13,,Payee,TRUE\r\n",
            ",-1.23  USD            ,,,14,,Payee,TRUE\r\n",
            ", 0.000 CAD            ,,,15,,Payee,TRUE\r\n",
            ", 1.20  USD            ,,,17,,,TRUE\r\n",
            ",-1.20  USD            ,,,18,,,TRUE\r\n",
        ),
    );
}

#[test]
fn bql_12_csv_quotes_strings_and_marks_missing_rows() {
    let ledger = load(BQL_12);
    assert_cli_output(
        "SELECT 'a,\"b\"' AS txt, 'É,謎' AS name, '' AS a, NULL AS missing FROM #",
        &ledger,
        concat!(
            " txt   nam  a  m\n",
            "-----  ---  -  -\n",
            "a,\"b\"  É,謎      \n",
        ),
        concat!("txt,name,a,missing\r\n", "\"a,\"\"b\"\"\",\"É,謎\",,\r\n",),
    );
    assert_cli_output(
        concat!("SELECT 'a\n", "b' AS multiline, 'lead' AS text FROM #",),
        &ledger,
        concat!("mul  text\n", "---  ----\n", "a\n", "b  lead\n",),
        concat!("multiline,text\r\n", "\"a\n", "b\",lead\r\n",),
    );
    assert_cli_output("select payee where FALSE", &ledger, "", "payee\r\n");
    assert_cli_output(
        "select NULL as missing from #",
        &ledger,
        concat!("m\n", "-\n", " \n",),
        concat!("missing\r\n", "\"\"\r\n",),
    );
    assert_cli_output(
        "select * from #",
        &ledger,
        concat!("\n", "\n", "\n",),
        concat!("\r\n", "\r\n",),
    );
}

#[test]
fn bql_12_print_renders_ledger_syntax_in_both_formats() {
    let ledger = load(BQL_12);
    let expected = concat!(
        "2000-01-01 open Assets:Stock                                    XYZ \"FIFO\"\n",
        "  broker: \"Broker\"\n",
        "2000-01-01 open Assets:Cash                                     USD\n",
        "2000-01-01 open Expenses:Fee                                    CAD\n",
        "2000-01-01 open Equity:Opening                                  USD\n",
        "\n",
        "2000-01-01 commodity USD\n",
        "  symbol: \"$\"\n",
        "\n",
        "2000-01-01 commodity XYZ\n",
        "\n",
        "2000-01-02 * \"Payee\" \"narration\" #alpha #beta ^link\n",
        "  purpose: \"enter\"\n",
        "  ! Assets:Stock    2.0 XYZ {1.23 USD, 2000-01-02, \"lot\"} @ 2.34 USD\n",
        "    comment: \"posting\"\n",
        "  Assets:Cash     -1.23 USD\n",
        "  Assets:Cash     -1.23 USD\n",
        "  Expenses:Fee    0.000 CAD\n",
        "\n",
        "2000-01-03 ! \n",
        "  Assets:Cash      1.20 USD\n",
        "  Equity:Opening  -1.20 USD\n",
        "\n",
        "2000-01-04 balance Assets:Cash                                     -1.26 ~ 0.01 USD\n",
        "\n",
        "2000-01-05 note Assets:Cash \"cash note\" #alpha ^link\n",
        "\n",
        "2000-01-05 event \"location\" \"San José\"\n",
        "\n",
        "2000-01-05 price XYZ                                  9.40 USD\n",
        "\n",
        "2000-01-06 close Expenses:Fee\n",
        "\n",
        "2000-01-07 query \"q0\" \"select * from #postings order by lineno\"\n",
        "2000-01-07 query \"q1\" \"select * from #transactions order by date\"\n",
        "2000-01-07 query \"q2\" \"select * from #prices\"\n",
        "2000-01-07 query \"q3\" \"select * from #balances\"\n",
        "2000-01-07 query \"q4\" \"select * from #notes\"\n",
        "2000-01-07 query \"q5\" \"select * from #events\"\n",
        "2000-01-07 query \"q6\" \"select * from #documents\"\n",
        "2000-01-07 query \"q7\" \"select * from #accounts order by account\"\n",
        "2000-01-07 query \"q8\" \"select * from #commodities order by name\"\n",
        "2000-01-07 query \"q9\" \"select type,description,tags,links,accounts from #entries order by lineno\"\n",
        "2000-01-07 query \"q10\" \"select * from #\"\n",
        "2000-01-07 query \"q11\" \"select entry.date,entry.meta['purpose'],position.units,position.cost.number,price.currency,posting_flag,other_accounts,description,cost_label,weight from #postings order by lineno\"\n",
        "2000-01-07 query \"q12\" \"select open.currencies,open.booking,close.date,open.meta['broker'] from #accounts order by account\"\n",
        "2000-01-07 query \"q14\" \"select str(position),repr(cost_date),str(other_accounts) from #postings order by lineno\"\n",
    );
    assert_cli_output("PRINT FROM type != 'document'", &ledger, expected, expected);
    let ledger = load(BQL_1);
    let expected = concat!(
        "2000-01-01 open Assets:A\n",
        "2000-01-01 open Equity:B\n",
        "\n",
        "2000-01-02 * \"t\"\n",
        "  Assets:A   1 USD\n",
        "  Equity:B  -1 USD\n",
        "\n",
        "2000-01-03 query \"q0\" \"select account, position order by account desc\"\n",
        "2000-01-03 query \"q1\" \"balances\"\n",
        "2000-01-03 query \"q2\" \"journal\"\n",
        "2000-01-03 query \"q3\" \"print\"\n",
    );
    assert_cli_output("PRINT", &ledger, expected, expected);
    let ledger = load(BQL_12);
    let expected = concat!(
        "\n",
        "2000-01-02 * \"Payee\" \"narration\" #alpha #beta ^link\n",
        "  purpose: \"enter\"\n",
        "  ! Assets:Stock    2.0 XYZ {1.23 USD, 2000-01-02, \"lot\"} @ 2.34 USD\n",
        "    comment: \"posting\"\n",
        "  Assets:Cash     -1.23 USD\n",
        "  Assets:Cash     -1.23 USD\n",
        "  Expenses:Fee    0.000 CAD\n",
        "\n",
        "2000-01-03 ! \n",
        "  Assets:Cash      1.20 USD\n",
        "  Equity:Opening  -1.20 USD\n",
    );
    assert_cli_output(
        "PRINT FROM type = 'transaction'",
        &ledger,
        expected,
        expected,
    );
}

#[test]
fn cost_8_null_date_sorts_first_and_is_omitted_in_text() {
    let ledger = load(include_str!(
        "../../../tests/ledgers/booking/COST-8-good.bean"
    ));
    let result = query(
        "select cost_date,position.cost,str(position),repr(position.cost) where account='Assets:A' order by cost_date",
        &ledger,
    );
    assert!(result.csv(&ledger.1.dcontext).starts_with("cost_date,position.cost,str(position),repr(position.cost)\r\n, 3 USD,3.00 ABC {3.333333333333333333333333333 USD},"));
    assert!(result.text(&ledger.1.dcontext).contains("date=None"));
    let descending = query(
        "select cost_date,position.cost.date as acquired where account='Assets:A' order by cost_date desc",
        &ledger,
    );
    assert_eq!(
        descending.csv(&ledger.1.dcontext),
        "cost_date,acquired\r\n2001-01-02,2001-01-02\r\n,\r\n"
    );
    assert!(
        query("print", &ledger)
            .text(&ledger.1.dcontext)
            .contains("ABC {3.333333333333333333333333333 USD}")
    );
}

#[test]
fn bql_22_metadata_aggregates_hide_internal_fields_only_for_display() {
    let ledger = load(include_str!("../../../tests/ledgers/bql/BQL-22-good.bean"));
    let result = query("select first(meta),last(meta) from #transactions", &ledger);
    assert_eq!(
        result.csv(&ledger.1.dcontext),
        "first(meta),last(meta)\r\n{'marker': 'visible'},{}\r\n"
    );
}

#[test]
fn bql_20_metadata_overrides_the_physical_source() {
    let ledger = load(include_str!("../../../tests/ledgers/bql/BQL-20-good.bean"));
    let result = query(
        "select filename,lineno from #entries where type='open'",
        &ledger,
    );
    assert_eq!(
        result.csv(&ledger.1.dcontext),
        "filename,lineno\r\nmanual.bean,999\r\n"
    );
}
