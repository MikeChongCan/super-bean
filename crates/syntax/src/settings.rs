use super::*;
pub(super) fn roots(o: &Options) -> Arc<[String; 5]> {
    Arc::new([
        o.name_assets.clone(),
        o.name_liabilities.clone(),
        o.name_equity.clone(),
        o.name_income.clone(),
        o.name_expenses.clone(),
    ])
}
pub(super) fn booking(s: &str) -> Option<Booking> {
    Some(match s {
        "STRICT" => Booking::Strict,
        "STRICT_WITH_SIZE" => Booking::StrictWithSize,
        "FIFO" => Booking::Fifo,
        "LIFO" => Booking::Lifo,
        "HIFO" => Booking::Hifo,
        "AVERAGE" => Booking::Average,
        "NONE" => Booking::None,
        _ => return None,
    })
}
fn valid_name(name: &str, root: bool) -> bool {
    use std::sync::LazyLock;
    static ROOT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^\p{Lu}[\p{Lu}\p{Ll}\p{Nd}-]*$").expect("root grammar")
    });
    static LEAF: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^[\p{Lu}\p{Nd}][\p{Lu}\p{Ll}\p{Nd}-]*$").expect("component grammar")
    });
    if root {
        ROOT.is_match(name)
    } else {
        name.split(':').all(|c| LEAF.is_match(c))
    }
}
impl State {
    fn option(&mut self, key: &str, v: &str, line: u32) -> Option<()> {
        let warning = match key {
            "inferred_tolerance_multiplier" => Some("Renamed to 'tolerance_multiplier'."),
            "allow_pipe_separator" => {
                Some("Allowing pipe separator temporarily; this will go away eventually.")
            }
            "allow_deprecated_none_for_tags_and_links" => {
                Some("Allowing None for tags and link will go away eventually.")
            }
            _ => None,
        };
        if let Some(warning) = warning {
            self.error(line, ErrorCode::DeprecatedOption, warning);
        }
        let o = &mut self.options;
        let b = matches!(v.to_ascii_lowercase().as_str(), "yes" | "true" | "1");
        match key {
            "include" => o.include.push(v.into()),
            "title" => o.title = v.into(),
            "operating_currency" => o.operating_currency.push(v.into()),
            "render_commas" => o.render_commas = b,
            "name_assets" | "name_liabilities" | "name_equity" | "name_income"
            | "name_expenses" => {
                self.limits
                    .charge(self.roots.iter().map(String::len).sum())
                    .ok()?;
                match key {
                    "name_assets" => o.name_assets = v.into(),
                    "name_liabilities" => o.name_liabilities = v.into(),
                    "name_equity" => o.name_equity = v.into(),
                    "name_income" => o.name_income = v.into(),
                    _ => o.name_expenses = v.into(),
                }
                self.roots = roots(o);
            }
            "account_previous_balances" => o.account_previous_balances = v.into(),
            "account_previous_earnings" => o.account_previous_earnings = v.into(),
            "account_previous_conversions" => o.account_previous_conversions = v.into(),
            "account_current_earnings" => o.account_current_earnings = v.into(),
            "account_current_conversions" => o.account_current_conversions = v.into(),
            "account_rounding" => o.account_rounding = Some(v.into()),
            "account_unrealized_gains" => o.account_unrealized_gains = v.into(),
            "conversion_currency" => o.conversion_currency = v.into(),
            "inferred_tolerance_default" | "display_precision" => {
                let (currency, n) = v.split_once(':')?;
                let n = &n[..n
                    .bytes()
                    .take_while(|b| b.is_ascii_digit() || *b == b'.')
                    .count()];
                let value = n.parse().ok()?;
                if key == "display_precision" {
                    o.display_precision.insert(currency.into(), value);
                } else {
                    o.inferred_tolerance_default.insert(currency.into(), value);
                }
            }
            "inferred_tolerance_multiplier" | "tolerance_multiplier" => {
                o.tolerance_multiplier = v.parse().ok()?
            }
            "infer_tolerance_from_cost" => o.infer_tolerance_from_cost = b,
            "documents" => o.documents.push(v.into()),
            "plugin_processing_mode" => {
                o.plugin_processing_mode = match v {
                    "default" => ProcessingMode::Default,
                    "raw" => ProcessingMode::Raw,
                    _ => return None,
                }
            }
            "booking_method" => o.booking_method = booking(v)?,
            "insert_pythonpath" => o.insert_pythonpath = b,
            "long_string_maxlines" => {
                if let Ok(n) = v.parse() {
                    o.long_string_maxlines = n
                }
            }
            "use_precise_interpolation" => o.use_precise_interpolation = b,
            "allow_pipe_separator" => o.allow_pipe_separator = b,
            "allow_deprecated_none_for_tags_and_links" => {
                o.allow_deprecated_none_for_tags_and_links = b
            }
            _ => return None,
        }
        Some(())
    }
}
impl Cursor<'_> {
    pub(super) fn declaration(&mut self) -> Fallible<Declaration> {
        use Declaration::*;
        let line = self.line();
        let decl = match self.peek() {
            "option" => {
                self.take()?;
                Option(self.string()?, self.string()?)
            }
            "include" => {
                self.take()?;
                Include(self.string()?)
            }
            "plugin" => {
                self.take()?;
                Plugin(
                    self.string()?,
                    if self.kind() == Some(K::String) {
                        Some(self.string()?)
                    } else {
                        None
                    },
                )
            }
            "pushtag" | "poptag" => {
                let push = self.take()? == "pushtag";
                let s = self.expect(K::Tag)?[1..].into();
                if push { PushTag(s) } else { PopTag(s) }
            }
            "pushmeta" => {
                self.take()?;
                PushMeta(self.key()?, self.value(false)?.value)
            }
            "popmeta" => {
                self.take()?;
                PopMeta(self.key()?)
            }
            _ => return Err(BAD),
        };
        self.end()?;
        let st = &mut self.state;
        match &decl {
            Option(k, v) => {
                let root = k.starts_with("name_");
                let leaf = k.starts_with("account_");
                let invalid_account = if root && !valid_name(v, true) {
                    Some("root")
                } else if leaf && !valid_name(v, false) {
                    Some("leaf")
                } else {
                    None
                };
                if (root || leaf)
                    && let Err(reason) = check_account_size(v)
                {
                    st.error(
                        line,
                        ErrorCode::InvalidOption,
                        &format!("Error for option '{k}': {reason}"),
                    );
                } else if let Some(kind) = invalid_account {
                    st.error(
                        line,
                        ErrorCode::InvalidOption,
                        &format!("Error for option '{k}': Invalid {kind} account name: '{v}'"),
                    );
                } else if matches!(
                    k.as_str(),
                    "filename" | "plugin" | "input_hash" | "commodities" | "dcontext"
                ) {
                    st.error(
                        line,
                        ErrorCode::InvalidOption,
                        &format!("Option '{k}' may not be set"),
                    );
                } else if st.option(k, v, line).is_none() {
                    st.error(
                        line,
                        ErrorCode::InvalidOption,
                        &format!("Error for option '{k}': Invalid value '{v}'"),
                    );
                }
            }
            Include(s) => st.options.include.push(s.clone()),
            Plugin(m, c) => st.options.plugin.push((m.clone(), c.clone())),
            PushTag(s) => *st.tags.entry(s.clone()).or_default() += 1,
            PopTag(s) => {
                if let Some(n) = st.tags.get_mut(s) {
                    *n -= 1;
                    if *n == 0 {
                        st.tags.remove(s);
                    }
                } else {
                    st.error(
                        line,
                        ErrorCode::Parser,
                        &format!("Attempting to pop absent tag: '{s}'"),
                    )
                }
            }
            PushMeta(k, v) => st
                .meta
                .entry(k.clone())
                .or_insert_with(|| (line as usize, vec![]))
                .1
                .push(v.clone()),
            PopMeta(k) => {
                if let Some((_, v)) = st.meta.get_mut(k) {
                    v.pop();
                    if v.is_empty() {
                        st.meta.remove(k);
                    }
                } else {
                    st.error(
                        line,
                        ErrorCode::Parser,
                        &format!("Attempting to pop absent metadata key: '{k}'"),
                    )
                }
            }
        }
        Ok(decl)
    }
}
