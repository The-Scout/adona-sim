//! Deposits: what is in the ground.
//!
//! A deposit is a finite stock of one commodity at a place. It is real in
//! the same sense as everything else: what is drawn from it is exactly what
//! it loses, and it never refills. Nothing here says how it is got out.
//! That is industry's business: a facility at the place runs a recipe that
//! takes from the ground, with whatever labour and time that recipe needs.

use crate::catalog::Grade;
use crate::check::{Rule, Violation};
use crate::events::EventKind;
use crate::ids::*;
use crate::things::Origin;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DepositSpec {
    pub place: PlaceId,
    pub commodity: CommodityId,
    pub grade: Grade,
    /// How much is in the ground at the start.
    pub quantity: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deposit {
    pub id: DepositId,
    pub place: PlaceId,
    pub commodity: CommodityId,
    pub grade: Grade,
    /// How much was in the ground when the scenario began.
    pub initial: u64,
    /// How much is still in the ground.
    pub remaining: u64,
}

impl World {
    /// The deposits at a place, in the order they were defined.
    pub fn deposits_at(&self, place: PlaceId) -> impl Iterator<Item = &Deposit> {
        self.deposits_at
            .get(&place)
            .into_iter()
            .flatten()
            .filter_map(|id| self.deposits.get(id))
    }

    pub(crate) fn add_deposit(&mut self, spec: DepositSpec) -> Result<DepositId, SimError> {
        self.place(spec.place)?;
        let commodity = self.catalog.commodity(spec.commodity)?;
        // What comes out of the ground is the start of every chain of
        // production, and recipes are held to balance by mass. Something
        // weightless in the ground would be a way around that.
        if commodity.spec.unit_mass.0 == 0 {
            return Err(SimError::InvalidDefinition(
                "what is in the ground must have mass",
            ));
        }
        if spec.quantity == 0 {
            return Err(SimError::InvalidDefinition("a deposit needs a quantity"));
        }
        let id = DepositId(self.ids.take()?);
        self.deposits.insert(
            id,
            Deposit {
                id,
                place: spec.place,
                commodity: spec.commodity,
                grade: spec.grade,
                initial: spec.quantity,
                remaining: spec.quantity,
            },
        );
        self.deposits_at.entry(spec.place).or_default().insert(id);
        Ok(id)
    }

    /// Takes `quantity` out of a deposit for a job. The caller has already
    /// made sure that much is there.
    pub(crate) fn draw(
        &mut self,
        deposit: DepositId,
        quantity: u64,
        job: JobId,
    ) -> Result<(), SimError> {
        let record = self
            .deposits
            .get_mut(&deposit)
            .ok_or(SimError::UnknownDeposit(deposit))?;
        // The plan never asks for more than is there, so falling short
        // here means the arithmetic went wrong, not the supply.
        let left = record
            .remaining
            .checked_sub(quantity)
            .ok_or(SimError::Overflow)?;
        record.remaining = left;
        self.emit(EventKind::GroundDrawn {
            deposit,
            job,
            quantity,
        });
        if left == 0 {
            self.emit(EventKind::DepositExhausted { deposit });
        }
        Ok(())
    }

    pub(crate) fn find_deposit_violations(&self, out: &mut Vec<Violation>) {
        // One pass over things to total what is in play from each deposit,
        // rather than a scan of all things per deposit.
        let mut in_play: BTreeMap<DepositId, u128> = BTreeMap::new();
        for thing in self.things.iter() {
            if let Origin::Extracted { deposit } = thing.origin {
                // u128 cannot overflow summing u64 quantities.
                *in_play.entry(deposit).or_default() += u128::from(thing.quantity());
                if !self.deposits.contains_key(&deposit) {
                    out.push(Violation::new(
                        Rule::ReferencesResolve,
                        format!("{} came from unknown {deposit}", thing.id),
                    ));
                }
            }
        }

        let mut indexed: BTreeSet<DepositId> = BTreeSet::new();
        for (place, deposits) in &self.deposits_at {
            for id in deposits {
                indexed.insert(*id);
                if self.deposits.get(id).map(|deposit| deposit.place) != Some(*place) {
                    out.push(Violation::new(
                        Rule::IndexesAgree,
                        format!("{id} is listed at {place} but is not there"),
                    ));
                }
            }
        }

        for deposit in self.deposits.values() {
            if !self.places.contains_key(&deposit.place) {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!("{} is at unknown {}", deposit.id, deposit.place),
                ));
            }
            if !indexed.contains(&deposit.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("{} is missing from the list of its place", deposit.id),
                ));
            }
            if deposit.remaining > deposit.initial {
                out.push(Violation::new(
                    Rule::DepositsOnlyShrink,
                    format!("{} holds more than it started with", deposit.id),
                ));
            }
            // Only a run that does nothing but dig stamps its output with
            // the deposit, and a recipe cannot make more mass than it uses,
            // so what carries a deposit's stamp can never exceed what left
            // that deposit.
            let brought_up = u128::from(deposit.initial.saturating_sub(deposit.remaining));
            let existing = in_play.get(&deposit.id).copied().unwrap_or(0);
            if existing > brought_up {
                out.push(Violation::new(
                    Rule::DepositsOnlyShrink,
                    format!(
                        "{existing} units from {} exist but only {brought_up} left the ground",
                        deposit.id
                    ),
                ));
            }
        }
    }
}
