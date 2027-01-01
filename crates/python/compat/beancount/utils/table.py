"""Tabular output for plugin reports."""

import csv
import io
from collections import namedtuple

Table = namedtuple("Table", "columns header body")


def attribute_to_title(fieldname):
    return fieldname.replace("_", " ").title()


def create_table(rows, field_spec=None):
    if field_spec is None:
        field_spec = type(rows[0])._fields
    columns = []
    header = []
    formatters = []
    for spec in field_spec:
        parts = list(spec) if isinstance(spec, (tuple, list)) else [spec]
        name, title, formatter = (parts + [None, None])[:3]
        columns.append(name)
        header.append(
            title
            or (f"Field {name}" if isinstance(name, int) else attribute_to_title(name))
        )
        formatters.append(formatter or str)
    body = []
    for row in rows:
        values = []
        for key, formatter in zip(columns, formatters):
            value = row[key] if isinstance(key, int) else getattr(row, key)
            values.append("" if value is None else formatter(value))
        body.append(values)
    return Table(columns, header, body)


def compute_table_widths(rows):
    iterator = iter(rows)
    widths = [len(str(item)) for item in next(iterator)]
    for row in iterator:
        if len(row) != len(widths):
            raise IndexError("Invalid number of rows")
        for index, item in enumerate(row):
            widths[index] = max(widths[index], len(str(item)))
    return widths


def table_to_text(table, column_interspace=" ", formats=None):
    widths = compute_table_widths([table.header, *table.body])
    formats = formats or {}
    flags = [formats.get(name, formats.get("*", "<")) for name in table.columns]

    def line(row):
        return (
            column_interspace.join(
                f"{value:{align}{width}}"
                for value, align, width in zip(row, flags, widths)
            )
            + "\n"
        )

    rule = column_interspace.join("-" * width for width in widths) + "\n"
    return line(table.header) + rule + "".join(map(line, table.body)) + rule


def table_to_csv(table, file=None, **kwargs):
    output = io.StringIO() if file is None else file
    writer = csv.writer(output, **kwargs)
    if table.header:
        writer.writerow(table.header)
    writer.writerows(table.body)
    if file is None:
        return output.getvalue()


def table_to_html(table, classes=None, file=None):
    output = io.StringIO() if file is None else file

    def section(name, rows, tag):
        output.write(f"  <{name}>\n")
        for row in rows:
            output.write("    <tr>\n")
            for value in row:
                output.write(f"      <{tag}>{value}</{tag}>\n")
            output.write("    </tr>\n")
        output.write(f"  </{name}>\n")

    css = " ".join(classes or [])
    output.write(f'<table class="{css}">\n')
    if table.header:
        section("thead", [table.header], "th")
    section("tbody", table.body, "td")
    output.write("</table>\n")
    if file is None:
        return output.getvalue()


def render_table(table_, output, output_format, css_id=None, css_class=None):
    if output_format in ("txt", "text"):
        output.write(table_to_text(table_, "  ", {"*": ">"}))
    elif output_format == "csv":
        table_to_csv(table_, file=output)
    elif output_format in ("html", "htmldiv"):
        if output_format == "html":
            output.write("<html>\n<body>\n")
        output.write(f'<div id="{css_id}">\n' if css_id else "<div>\n")
        table_to_html(table_, [css_class] if css_class else [], file=output)
        output.write("</div>\n")
        if output_format == "html":
            output.write("</body>\n</html>\n")
    else:
        raise NotImplementedError("Unsupported format: " + output_format)
