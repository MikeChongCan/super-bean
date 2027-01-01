use super::*;
pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("close_tree takes no configuration".into());
    }
    let mut opened = BTreeSet::new();
    let mut closed = BTreeSet::new();
    for d in &entries {
        match &d.entry {
            Entry::Open { account, .. } => {
                opened.insert(account.clone());
            }
            Entry::Close { account } => {
                closed.insert(account.clone());
            }
            _ => {}
        }
    }
    let mut out = vec![];
    for d in entries {
        if let Entry::Close { account } = &d.entry {
            let prefix = format!("{account}:");
            for child in opened
                .range(Account::from(prefix.clone())..)
                .take_while(|a| a.as_str().starts_with(&prefix))
            {
                if closed.insert(child.clone()) {
                    out.push(Directive {
                        source: Source::plugin("<beancount.plugins.close_tree>", 0),
                        span: None,
                        date: d.date,
                        meta: Metadata::default(),
                        entry: Entry::Close {
                            account: child.clone(),
                        },
                    });
                }
            }
            if !opened.contains(account) {
                continue;
            }
        }
        out.push(d);
    }
    Ok((out, vec![]))
}
