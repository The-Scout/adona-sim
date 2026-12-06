//! Money.
//!
//! Money is a ledger of accounts and the only way a balance changes is a
//! transfer from another account. Wages, taxes, purchases and upkeep are all
//! transfers, so every unit an actor spends is a unit someone else receives.
//!
//! New money enters only through `Ledger::issue`, which records the total
//! ever issued per currency. The books therefore always balance: the sum of
//! every account in a currency equals what was issued in it. Nothing can
//! mint by accident, and a treasury that grows did so at somebody's expense.

use crate::check::{Rule, Violation};
use crate::ids::*;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// An amount in a currency's smallest unit.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Money(pub i64);

impl Money {
    pub const ZERO: Money = Money(0);

    pub fn is_positive(self) -> bool {
        self.0 > 0
    }

    pub fn plus(self, other: Money) -> Result<Money, SimError> {
        self.0
            .checked_add(other.0)
            .map(Money)
            .ok_or(SimError::Overflow)
    }

    pub fn minus(self, other: Money) -> Result<Money, SimError> {
        self.0
            .checked_sub(other.0)
            .map(Money)
            .ok_or(SimError::Overflow)
    }
}

impl std::fmt::Display for Money {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A share of something, in parts per ten thousand: 250 is two and a half
/// per cent. Whole numbers only, like everything else, so that a tax or a
/// budget comes to the same amount on every machine.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Share(pub u16);

impl Share {
    pub const NONE: Share = Share(0);
    pub const ALL: Share = Share(10_000);

    /// A share cannot be more than the whole.
    pub fn is_valid(self) -> bool {
        self <= Share::ALL
    }

    /// This share of `amount`, rounded down, so that the shares taken from
    /// a sum can never add up to more than the sum.
    pub fn of(self, amount: Money) -> Money {
        // An i64 times a u16 always fits in an i128, and the quotient is
        // no larger than `amount` for any valid share. A share over the
        // whole is refused wherever one is accepted; should one get here
        // anyway it is treated as the whole rather than trusted.
        let parts = i128::from(self.0.min(Share::ALL.0));
        let scaled = i128::from(amount.0) * parts / i128::from(Share::ALL.0);
        Money(i64::try_from(scaled).unwrap_or(amount.0))
    }

    /// This share of a count of things, rounded down.
    pub fn of_count(self, count: u64) -> u64 {
        // The same reasoning as for money: a u64 times a u16 fits in a
        // u128, and no valid share of `count` is more than `count`.
        let parts = u128::from(self.0.min(Share::ALL.0));
        let scaled = u128::from(count) * parts / u128::from(Share::ALL.0);
        u64::try_from(scaled).unwrap_or(count)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Currency {
    pub id: CurrencyId,
    pub key: String,
    /// Everything ever issued in this currency.
    pub issued: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    pub holder: ActorId,
    pub currency: CurrencyId,
    pub balance: Money,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    currencies: BTreeMap<CurrencyId, Currency>,
    currency_keys: BTreeMap<String, CurrencyId>,
    accounts: BTreeMap<AccountId, Account>,
}

impl Ledger {
    pub fn currency(&self, id: CurrencyId) -> Result<&Currency, SimError> {
        self.currencies
            .get(&id)
            .ok_or(SimError::UnknownCurrency(id))
    }

    pub fn currency_by_key(&self, key: &str) -> Option<CurrencyId> {
        self.currency_keys.get(key).copied()
    }

    pub fn currencies(&self) -> impl Iterator<Item = &Currency> {
        self.currencies.values()
    }

    pub fn currency_count(&self) -> usize {
        self.currencies.len()
    }

    pub fn account(&self, id: AccountId) -> Result<&Account, SimError> {
        self.accounts.get(&id).ok_or(SimError::UnknownAccount(id))
    }

    pub fn accounts(&self) -> impl Iterator<Item = &Account> {
        self.accounts.values()
    }

    pub fn balance(&self, id: AccountId) -> Result<Money, SimError> {
        Ok(self.account(id)?.balance)
    }

    pub(crate) fn add_currency(&mut self, id: CurrencyId, key: &str) -> Result<(), SimError> {
        if key.is_empty() {
            return Err(SimError::InvalidDefinition("a currency needs a key"));
        }
        if self.currency_keys.contains_key(key) {
            return Err(SimError::DuplicateKey(key.to_string()));
        }
        self.currency_keys.insert(key.to_string(), id);
        self.currencies.insert(
            id,
            Currency {
                id,
                key: key.to_string(),
                issued: Money::ZERO,
            },
        );
        Ok(())
    }

    pub(crate) fn open(
        &mut self,
        id: AccountId,
        holder: ActorId,
        currency: CurrencyId,
    ) -> Result<(), SimError> {
        self.currency(currency)?;
        self.accounts.insert(
            id,
            Account {
                id,
                holder,
                currency,
                balance: Money::ZERO,
            },
        );
        Ok(())
    }

    /// Creates new money in `to`. The one place money comes from; every call
    /// raises the currency's issued total by the same amount.
    pub(crate) fn issue(&mut self, to: AccountId, amount: Money) -> Result<(), SimError> {
        if !amount.is_positive() {
            return Err(SimError::NothingToDo);
        }
        let account = self.account(to)?;
        let balance = account.balance.plus(amount)?;
        let currency = account.currency;
        let issued = self.currency(currency)?.issued.plus(amount)?;
        // Both sums are known good, so the two writes below cannot leave the
        // books half-updated.
        if let Some(record) = self.currencies.get_mut(&currency) {
            record.issued = issued;
        }
        if let Some(record) = self.accounts.get_mut(&to) {
            record.balance = balance;
        }
        Ok(())
    }

    pub(crate) fn transfer(
        &mut self,
        from: AccountId,
        to: AccountId,
        amount: Money,
    ) -> Result<(), SimError> {
        if !amount.is_positive() || from == to {
            return Err(SimError::NothingToDo);
        }
        let source = self.account(from)?;
        let target = self.account(to)?;
        if source.currency != target.currency {
            return Err(SimError::CurrencyMismatch);
        }
        if source.balance < amount {
            return Err(SimError::InsufficientFunds {
                account: from,
                wanted: amount,
                available: source.balance,
            });
        }
        let source_after = source.balance.minus(amount)?;
        let target_after = target.balance.plus(amount)?;
        if let Some(record) = self.accounts.get_mut(&from) {
            record.balance = source_after;
        }
        if let Some(record) = self.accounts.get_mut(&to) {
            record.balance = target_after;
        }
        Ok(())
    }

    pub(crate) fn find_violations(&self, out: &mut Vec<Violation>) {
        let mut totals: BTreeMap<CurrencyId, i128> = BTreeMap::new();
        for account in self.accounts.values() {
            if account.balance < Money::ZERO {
                out.push(Violation::new(
                    Rule::MoneyConserved,
                    format!("{} is overdrawn at {}", account.id, account.balance),
                ));
            }
            if !self.currencies.contains_key(&account.currency) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} is in unknown {}", account.id, account.currency),
                ));
            }
            // i128 cannot overflow summing i64 balances.
            *totals.entry(account.currency).or_default() += i128::from(account.balance.0);
        }
        for currency in self.currencies.values() {
            let held = totals.get(&currency.id).copied().unwrap_or(0);
            if held != i128::from(currency.issued.0) {
                out.push(Violation::new(
                    Rule::MoneyConserved,
                    format!(
                        "{} ({}): accounts hold {held} but {} was issued",
                        currency.id, currency.key, currency.issued
                    ),
                ));
            }
            if self.currency_keys.get(&currency.key) != Some(&currency.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!(
                        "key {:?} does not lead back to {}",
                        currency.key, currency.id
                    ),
                ));
            }
        }
    }
}
