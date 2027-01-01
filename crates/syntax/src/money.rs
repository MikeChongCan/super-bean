use super::*;
fn decimal(_: DecimalError) -> ErrorCode {
    ErrorCode::Decimal
}
fn zero() -> Fallible<Decimal> {
    "0".parse().map_err(decimal)
}
impl Cursor<'_> {
    pub(super) fn currency(&mut self) -> Fallible<Currency> {
        Ok(self.expect(K::Currency)?.into())
    }
    pub(super) fn expr(&mut self, min: u8, depth: usize) -> Fallible<Decimal> {
        if depth > self.state.limits.depth.min(64) {
            return Err(BAD);
        }
        let mut left = if self.eat("(") {
            let x = self.expr(0, depth + 1)?;
            self.need(")")?;
            x
        } else if self.eat("-") {
            self.expr(3, depth + 1)?.neg().map_err(decimal)?
        } else if self.eat("+") {
            self.expr(3, depth + 1)?
        } else {
            self.expect(K::Number)?
                .replace(',', "")
                .parse::<Decimal>()
                .map_err(decimal)?
        };
        loop {
            let op = self.peek();
            let prec = match op {
                "+" | "-" => 1,
                "*" | "/" => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.take()?;
            let right = self.expr(prec + 1, depth + 1)?;
            left = match op {
                "+" => left.add(&right),
                "-" => left.sub(&right),
                "*" => left.mul(&right),
                _ => left.div(&right),
            }
            .map_err(decimal)?;
        }
        Ok(left)
    }
    fn optional_number(&mut self) -> Fallible<Field<Decimal>> {
        if self.kind() == Some(K::Number) || matches!(self.peek(), "(" | "+" | "-") {
            Ok(Known(self.expr(0, 0)?))
        } else {
            Ok(Missing)
        }
    }
    fn observe(&mut self, n: &Field<Decimal>, c: &Field<Currency>) {
        if let (Known(n), Known(c)) = (n, c) {
            self.state
                .options
                .dcontext
                .currencies
                .entry(c.clone())
                .or_default()
                .observe(n)
        }
    }
    fn incomplete(&mut self) -> Fallible<ParsedAmount> {
        let number = self.optional_number()?;
        let currency = if self.kind() == Some(K::Currency) {
            Known(self.currency()?)
        } else {
            Missing
        };
        self.observe(&number, &currency);
        Ok(ParsedAmount { number, currency })
    }
    fn cost(&mut self) -> Fallible<CostSpec> {
        let line = self.line();
        let total = self.take()? == "{{";
        let close = if total { "}}" } else { "}" };
        let mut cost = CostSpec {
            number_per: Missing,
            number_total: None,
            currency: Missing,
            date: None,
            label: None,
            merge: false,
        };
        if self.eat(close) {
            return Ok(cost);
        }
        let mut seen = false;
        loop {
            match self.kind() {
                Some(K::Date(_)) => {
                    let date = self.date()?;
                    if cost.date.is_some() {
                        self.state.error(
                            line,
                            ErrorCode::Cost,
                            &format!("Duplicate date: '{date}'."),
                        )
                    } else {
                        cost.date = Some(date)
                    }
                }
                Some(K::String) => {
                    let label = self.string()?;
                    if cost.label.is_some() {
                        self.state.error(
                            line,
                            ErrorCode::Cost,
                            &format!("Duplicate label: '{label}'."),
                        )
                    } else {
                        cost.label = Some(label)
                    }
                }
                _ if self.eat("*") => {
                    self.state.error(
                        line,
                        ErrorCode::Cost,
                        if cost.merge {
                            "Duplicate merge-cost spec"
                        } else {
                            "Cost merging is not supported yet"
                        },
                    );
                    cost.merge = true
                }
                _ => {
                    let per = self.optional_number()?;
                    let extra = if self.eat("#") {
                        Some(self.optional_number()?)
                    } else {
                        None
                    };
                    let currency =
                        if extra.is_some() || per == Missing || self.kind() == Some(K::Currency) {
                            Known(self.currency()?)
                        } else {
                            Missing
                        };
                    self.observe(&per, &currency);
                    if let Some(n) = &extra {
                        self.observe(n, &currency)
                    }
                    if seen {
                        self.state
                            .error(line, ErrorCode::Cost, "Duplicate cost amount")
                    } else {
                        seen = true;
                        cost.currency = currency;
                        if total {
                            if extra.is_some() {
                                self.state.error(
                                    line,
                                    ErrorCode::Cost,
                                    "Per-unit cost may not be specified using total cost syntax",
                                )
                            }
                            cost.number_per = Known(zero()?);
                            cost.number_total = Some(extra.unwrap_or(per));
                        } else {
                            cost.number_per = per;
                            cost.number_total = extra
                        }
                    }
                }
            }
            if self.eat(close) {
                return Ok(cost);
            }
            self.need(",")?;
        }
    }
    fn price(
        &mut self,
        line: u32,
        units: &ParsedAmount,
        cost: Option<&CostSpec>,
    ) -> Fallible<Option<PriceSpec>> {
        let total = self.take()? == "@@";
        let mut price = self.incomplete()?;
        let written = self.state.source_only.then(|| {
            if total {
                PriceSpec::Total(price.clone())
            } else {
                PriceSpec::Unit(price.clone())
            }
        });
        if let Known(n) = &mut price.number
            && n.is_signed()
            && !n.is_zero()
        {
            self.state
                .error(line, ErrorCode::Parser, "Negative prices are not allowed");
            *n = n.abs().map_err(decimal)?;
        }
        if total {
            let Known(q) = &units.number else {
                self.state.error(
                    line,
                    ErrorCode::Parser,
                    "Total price on a posting without units",
                );
                return Ok(written);
            };
            if let Known(n) = &mut price.number {
                *n = if q.is_zero() {
                    zero()?
                } else {
                    n.div(&q.abs().map_err(decimal)?).map_err(decimal)?
                }
            }
        }
        if let (Some(Known(c)), Known(p)) = (cost.map(|v| &v.currency), &price.currency)
            && c != p
        {
            self.state.error(
                line,
                ErrorCode::Parser,
                "different price and cost currencies",
            );
        }
        Ok(Some(written.unwrap_or(PriceSpec::Unit(price))))
    }
    pub(super) fn posting(&mut self) -> Fallible<ParsedPosting> {
        let line = self.line();
        let span = Span {
            start: self.tokens[0].span.start,
            end: self.tokens.last().ok_or(BAD)?.span.end,
        };
        let flag = if self.kind() == Some(K::Account) {
            None
        } else {
            Some(self.flag()?)
        };
        let account = self.account()?;
        let missing = self.tokens.is_empty();
        let units = self.incomplete()?;
        let cost = if matches!(self.peek(), "{" | "{{") {
            Some(self.cost()?)
        } else {
            None
        };
        let price = if matches!(self.peek(), "@" | "@@") {
            self.price(line, &units, cost.as_ref())?
        } else {
            None
        };
        self.end()?;
        Ok(ParsedPosting {
            account,
            units: if missing { Missing } else { Known(units) },
            cost,
            price,
            flag,
            source: Some(self.state.source(line)),
            meta: None,
            span,
        })
    }
}
