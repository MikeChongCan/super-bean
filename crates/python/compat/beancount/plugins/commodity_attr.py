from collections import namedtuple

from ..core import data

__plugins__ = ("validate_commodity_attr",)

CommodityError = namedtuple("CommodityError", "source message entry")
ConfigError = namedtuple("ConfigError", "source message entry")


def validate_commodity_attr(entries, unused_options_map, config_str):
    attributes = eval(config_str, {})
    if not isinstance(attributes, dict):
        return entries, [
            ConfigError(
                data.new_metadata("<commodity_attr>", 0),
                "Invalid configuration for commodity_attr plugin; skipping.",
                None,
            )
        ]
    required = {
        key: set(values) if values is not None else set()
        for key, values in attributes.items()
    }
    errors = []
    for entry in entries:
        if not isinstance(entry, data.Commodity):
            continue
        for name, allowed in required.items():
            value = entry.meta.get(name)
            if value is None:
                message = (
                    f"Missing attribute '{name}' for Commodity directive {entry.currency}"
                )
            elif allowed and value not in allowed:
                message = (
                    f"Invalid value '{value}' for attribute {name}, "
                    f"Commodity directive {entry.currency}; valid options: "
                    + ", ".join(allowed)
                )
            else:
                continue
            errors.append(CommodityError(entry.meta, message, None))
    return entries, errors
