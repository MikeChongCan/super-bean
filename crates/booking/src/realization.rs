//! Account trees and balances from booked directives.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
};
use superbean_types::{
    Account, Amount, Cost, Currency, DecimalError, Directive, Entry, Inventory, Position, Posting,
    Value,
};

/// A posting with its transaction, or a directive associated with an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity<'a> {
    /// Directive that owns this activity.
    pub directive: &'a Directive,
    /// Posting within a transaction, when present.
    pub posting: Option<&'a Posting>,
}

/// A realized account and its children. The root has an empty name.
pub struct RealAccount<'a> {
    /// Full name.
    pub account: Account,
    /// Immediate children keyed by their local name.
    pub children: BTreeMap<String, Self>,
    /// Direct activity in input order.
    pub postings: Vec<Activity<'a>>,
    /// Direct balance of the node itself.
    pub balance: Inventory,
}

impl<'a> RealAccount<'a> {
    fn new(account: Account) -> Self {
        Self {
            account,
            children: BTreeMap::new(),
            postings: Vec::new(),
            balance: Inventory::default(),
        }
    }

    /// Find a full account name below this node, including the node itself.
    pub fn get(&self, account: &Account) -> Option<&Self> {
        if account == &self.account {
            return Some(self);
        }
        let suffix = if self.account.as_str().is_empty() {
            account.as_str()
        } else {
            account
                .as_str()
                .strip_prefix(self.account.as_str())?
                .strip_prefix(':')?
        };
        suffix
            .split(':')
            .try_fold(self, |node, component| node.children.get(component))
    }

    fn insert(&mut self, account: &Account) -> &mut Self {
        let mut node = self;
        let mut name = String::new();
        for component in account.components() {
            if !name.is_empty() {
                name.push(':');
            }
            name.push_str(component);
            node = node
                .children
                .entry(component.into())
                .or_insert_with(|| Self::new(name.as_str().into()));
        }
        node
    }

    /// Collect all nodes in lexical depth-first order.
    pub fn accounts(&self, leaf_only: bool) -> Vec<&Self> {
        let mut result = Vec::new();
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            if !leaf_only || node.children.is_empty() {
                result.push(node);
            }
            pending.extend(node.children.values().rev());
        }
        result
    }

    /// Combine balances in the subtree.
    pub fn total_balance(&self, leaf_only: bool) -> Result<Inventory, DecimalError> {
        let mut balance = InventoryBuilder::default();
        for node in self.accounts(leaf_only) {
            for pos in node.balance.iter() {
                balance.add(&pos.units, pos.cost.as_ref())?;
            }
        }
        Ok(balance.finish())
    }

    /// Collect the subtree's activity in directive order.
    pub fn all_postings(&self) -> Vec<Activity<'a>> {
        let mut result: Vec<_> = self
            .accounts(false)
            .into_iter()
            .flat_map(|account| account.postings.iter().copied())
            .collect();
        result.sort_by_key(|activity| activity.directive.sort_key());
        result
    }
}

impl Clone for RealAccount<'_> {
    fn clone(&self) -> Self {
        fn clone_node<'a>(node: &RealAccount<'a>) -> RealAccount<'a> {
            RealAccount {
                account: node.account.clone(),
                children: BTreeMap::new(),
                postings: node.postings.clone(),
                balance: node.balance.clone(),
            }
        }

        let mut root = clone_node(self);
        let mut pending = vec![(self, &mut root)];
        while let Some((source, target)) = pending.pop() {
            target.children = source
                .children
                .iter()
                .map(|(name, node)| (name.clone(), clone_node(node)))
                .collect();
            pending.extend(source.children.values().zip(target.children.values_mut()));
        }
        root
    }
}

impl PartialEq for RealAccount<'_> {
    fn eq(&self, other: &Self) -> bool {
        let mut pending = vec![(self, other)];
        while let Some((left, right)) = pending.pop() {
            if left.account != right.account
                || left.postings != right.postings
                || left.balance != right.balance
                || left.children.len() != right.children.len()
            {
                return false;
            }
            for ((name, node), (other_name, other_node)) in
                left.children.iter().zip(&right.children)
            {
                if name != other_name {
                    return false;
                }
                pending.push((node, other_node));
            }
        }
        true
    }
}

impl Eq for RealAccount<'_> {}

impl fmt::Debug for RealAccount<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(self.accounts(false).into_iter().map(|node| {
                (
                    &node.account,
                    (&node.postings, &node.balance, node.children.keys()),
                )
            }))
            .finish()
    }
}

impl Drop for RealAccount<'_> {
    fn drop(&mut self) {
        if !self.children.is_empty() {
            let mut pending: Vec<_> = std::mem::take(&mut self.children).into_values().collect();
            while let Some(mut node) = pending.pop() {
                pending.extend(std::mem::take(&mut node.children).into_values());
            }
        }
    }
}

/// Collect activity by the accounts named in each directive.
pub fn postings_by_account(entries: &[Directive]) -> BTreeMap<Account, Vec<Activity<'_>>> {
    let mut result: BTreeMap<Account, Vec<Activity<'_>>> = BTreeMap::new();
    for directive in entries {
        let mut add = |account: &Account, posting| {
            result
                .entry(account.clone())
                .or_default()
                .push(Activity { directive, posting });
        };
        match &directive.entry {
            Entry::Transaction(tx) => {
                for posting in &tx.postings {
                    add(&posting.account, Some(posting));
                }
            }
            Entry::Pad {
                account,
                source_account,
            } => {
                add(account, None);
                add(source_account, None);
            }
            Entry::Custom { values, .. } => {
                for argument in values {
                    if let Value::Account(account) = &argument.value {
                        add(account, None);
                    }
                }
            }
            Entry::Open { account, .. }
            | Entry::Close { account }
            | Entry::Balance { account, .. }
            | Entry::Note { account, .. }
            | Entry::Document { account, .. } => add(account, None),
            _ => {}
        }
    }
    result
}

/// Realize direct balances and activity, including specified empty accounts.
pub fn realize<'a, 'b>(
    entries: &'a [Directive],
    min_accounts: impl IntoIterator<Item = &'b Account>,
) -> Result<RealAccount<'a>, DecimalError> {
    let mut tree = RealAccount::new("".into());
    for (account, postings) in postings_by_account(entries) {
        let mut balance = InventoryBuilder::default();
        for activity in &postings {
            if let Some(posting) = activity.posting {
                balance.add(&posting.units, posting.cost.as_ref())?;
            }
        }
        let node = tree.insert(&account);
        node.balance = balance.finish();
        node.postings = postings;
    }
    for account in min_accounts {
        tree.insert(account);
    }
    Ok(tree)
}

type Lot = (Currency, Option<Cost>);

/// Preserve lot insertion order while accumulating without scanning the inventory.
#[derive(Default)]
pub struct InventoryBuilder {
    lots: HashMap<Lot, usize>,
    positions: Vec<Option<Position>>,
}

impl InventoryBuilder {
    /// Iterate over open lots in insertion order.
    pub fn positions(&self) -> impl Iterator<Item = &Position> {
        self.positions.iter().flatten()
    }

    /// Accumulate a posting without scanning all earlier lots.
    pub fn add(&mut self, units: &Amount, cost: Option<&Cost>) -> Result<(), DecimalError> {
        let key = (units.currency.clone(), cost.cloned());
        if let Some(&index) = self.lots.get(&key) {
            let pos = self.positions[index].as_mut().expect("indexed lot");
            let number = pos.units.number.add(&units.number)?;
            if number.is_zero() {
                self.positions[index] = None;
                self.lots.remove(&key);
            } else {
                pos.units.number = number;
            }
        } else if !units.number.is_zero() {
            self.lots.insert(key, self.positions.len());
            self.positions.push(Some(Position {
                units: units.clone(),
                cost: cost.cloned(),
            }));
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Inventory {
        Inventory::try_from(self.positions.into_iter().flatten().collect::<Vec<_>>())
            .expect("unique nonzero lots")
    }
}
