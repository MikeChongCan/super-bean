"""Value Python positions and postings."""

from decimal import Decimal

from . import prices
from .amount import Amount
from .data import Posting
from .number import MISSING
from .position import Cost, Position


def get_units(pos):
    assert isinstance(pos, (Position, Posting))
    return pos.units


def get_cost(pos):
    units = get_units(pos)
    if isinstance(pos.cost, Cost) and isinstance(pos.cost.number, Decimal):
        return Amount(units.number * pos.cost.number, pos.cost.currency)
    return units


def get_weight(pos):
    units = get_units(pos)
    if isinstance(pos.cost, Cost) and isinstance(pos.cost.number, Decimal):
        return get_cost(pos)
    price = getattr(pos, "price", None)
    if price is None:
        return units
    number = (
        MISSING
        if MISSING in (price.number, units.number)
        else price.number * units.number
    )
    return Amount(number, price.currency)


def _quote(pos):
    if isinstance(pos.cost, Cost):
        return pos.cost.currency
    price = getattr(pos, "price", None)
    return price.currency if price else None


def get_value(pos, price_map, date=None, output_date_prices=None):
    units = get_units(pos)
    quote = _quote(pos)
    if isinstance(quote, str):
        observation = prices.get_price(price_map, (units.currency, quote), date)
        if output_date_prices is not None:
            output_date_prices.append(observation)
        if observation[1] is not None:
            return Amount(units.number * observation[1], quote)
    return units


def convert_position(pos, target_currency, price_map, date=None):
    quote = _quote(pos)
    return convert_amount(
        get_units(pos), target_currency, price_map, date, (quote,) if quote else None
    )


def convert_amount(amt, target_currency, price_map, date=None, via=None):
    _, rate = prices.get_price(price_map, (amt.currency, target_currency), date)
    if rate is not None:
        return Amount(amt.number * rate, target_currency)
    if via:
        assert isinstance(via, (tuple, list))
        for intermediate in via:
            _, first = prices.get_price(price_map, (amt.currency, intermediate), date)
            if first is not None:
                _, second = prices.get_price(
                    price_map, (intermediate, target_currency), date
                )
                if second is not None:
                    return Amount(amt.number * first * second, target_currency)
    return amt
