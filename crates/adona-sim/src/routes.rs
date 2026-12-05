//! Routes: how places are joined.
//!
//! A route runs between two places, has a length, and is travelled in one
//! mode (by road, by sea, on foot: whatever the scenario defines). It can be
//! used in either direction. How long a journey takes follows from the
//! route's length and how fast the traveller moves in that mode, so the map
//! is distances and speeds, never a table of travel times that could drift
//! out of step with what is actually making the trip.
//!
//! Finding a way across the map is offered as a question the world can
//! answer ([`World::fastest_way`]), not something the simulation decides for
//! anyone. Whoever is giving orders picks the way and says so in a command.

use crate::catalog::Speed;
use crate::check::{Rule, Violation};
use crate::ids::*;
use crate::time::Span;
use crate::world::World;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A distance in metres.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Distance(pub u64);

/// Millimetres in a metre: the step between how distance and speed are
/// counted.
const MM_PER_M: u128 = 1_000;

/// How long it takes to cover `distance` at `speed`, rounded up to the
/// whole second, so a traveller is never somewhere before it could be.
pub fn travel_time(distance: Distance, speed: Speed) -> Result<Span, SimError> {
    if speed.0 == 0 {
        return Err(SimError::InvalidDefinition("a speed must be above zero"));
    }
    // u128 holds any u64 distance times a thousand.
    let millimetres = u128::from(distance.0) * MM_PER_M;
    let seconds = millimetres.div_ceil(u128::from(speed.0));
    u64::try_from(seconds)
        .map(Span)
        .map_err(|_| SimError::Overflow)
}

/// How far a traveller at `speed` gets in `time`, in whole metres.
pub fn distance_covered(speed: Speed, time: Span) -> Distance {
    // u128 holds any product of two u64s.
    let millimetres = u128::from(speed.0) * u128::from(time.0);
    Distance(u64::try_from(millimetres / MM_PER_M).unwrap_or(u64::MAX))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteSpec {
    pub key: String,
    pub a: PlaceId,
    pub b: PlaceId,
    pub mode: ModeId,
    pub length: Distance,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub id: RouteId,
    pub key: String,
    pub a: PlaceId,
    pub b: PlaceId,
    pub mode: ModeId,
    pub length: Distance,
}

impl Route {
    /// The far end as seen from `from`, if `from` is one of the ends.
    pub fn other_end(&self, from: PlaceId) -> Option<PlaceId> {
        if from == self.a {
            Some(self.b)
        } else if from == self.b {
            Some(self.a)
        } else {
            None
        }
    }
}

/// One leg of a journey: take this route to that place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub route: RouteId,
    pub to: PlaceId,
}

impl World {
    pub fn route(&self, id: RouteId) -> Result<&Route, SimError> {
        self.routes.get(&id).ok_or(SimError::UnknownRoute(id))
    }

    pub fn route_by_key(&self, key: &str) -> Option<RouteId> {
        self.route_keys.get(key).copied()
    }

    pub fn routes(&self) -> impl Iterator<Item = &Route> {
        self.routes.values()
    }

    /// The routes that start or end at `place`.
    pub fn routes_at(&self, place: PlaceId) -> impl Iterator<Item = &Route> {
        self.routes_at
            .get(&place)
            .into_iter()
            .flatten()
            .filter_map(|id| self.routes.get(id))
    }

    pub(crate) fn add_route(&mut self, spec: RouteSpec) -> Result<RouteId, SimError> {
        if spec.key.is_empty() {
            return Err(SimError::InvalidDefinition("a route needs a key"));
        }
        if self.route_keys.contains_key(&spec.key) {
            return Err(SimError::DuplicateKey(spec.key));
        }
        self.place(spec.a)?;
        self.place(spec.b)?;
        self.catalog.mode(spec.mode)?;
        if spec.a == spec.b {
            return Err(SimError::InvalidDefinition(
                "a route must join two different places",
            ));
        }
        if spec.length.0 == 0 {
            return Err(SimError::InvalidDefinition("a route must have some length"));
        }
        let id = RouteId(self.ids.take()?);
        // The key is stored twice, once to find the route and once on it.
        self.route_keys.insert(spec.key.clone(), id);
        self.routes_at.entry(spec.a).or_default().insert(id);
        self.routes_at.entry(spec.b).or_default().insert(id);
        self.routes.insert(
            id,
            Route {
                id,
                key: spec.key,
                a: spec.a,
                b: spec.b,
                mode: spec.mode,
                length: spec.length,
            },
        );
        Ok(id)
    }

    /// The quickest sequence of routes from one place to another for a
    /// traveller with these speeds, or `None` if there is no way through.
    /// Modes missing from `speeds` cannot be used at all.
    ///
    /// Among equally quick ways the choice is fixed by id order, so the same
    /// question always gets the same answer.
    pub fn fastest_way(
        &self,
        speeds: &BTreeMap<ModeId, Speed>,
        from: PlaceId,
        to: PlaceId,
    ) -> Result<Option<Vec<Step>>, SimError> {
        self.place(from)?;
        self.place(to)?;
        // Dijkstra's algorithm. The frontier is an ordered set of
        // (seconds so far, place), which doubles as the priority queue and
        // keeps ties deterministic.
        let mut best: BTreeMap<PlaceId, u64> = BTreeMap::from([(from, 0)]);
        let mut came_by: BTreeMap<PlaceId, (PlaceId, RouteId)> = BTreeMap::new();
        let mut frontier: BTreeSet<(u64, PlaceId)> = BTreeSet::from([(0, from)]);
        while let Some((so_far, place)) = frontier.pop_first() {
            if place == to {
                break;
            }
            for route in self.routes_at(place) {
                let Some(speed) = speeds.get(&route.mode) else {
                    continue;
                };
                let Some(next) = route.other_end(place) else {
                    continue;
                };
                let Some(total) = so_far.checked_add(travel_time(route.length, *speed)?.0) else {
                    // A journey too long to count is not a way worth offering.
                    continue;
                };
                if best.get(&next).is_none_or(|known| total < *known) {
                    if let Some(known) = best.insert(next, total) {
                        frontier.remove(&(known, next));
                    }
                    frontier.insert((total, next));
                    came_by.insert(next, (place, route.id));
                }
            }
        }
        if from != to && !came_by.contains_key(&to) {
            return Ok(None);
        }
        let mut steps = Vec::new();
        let mut at = to;
        while let Some((previous, route)) = came_by.get(&at) {
            steps.push(Step {
                route: *route,
                to: at,
            });
            at = *previous;
        }
        steps.reverse();
        Ok(Some(steps))
    }

    pub(crate) fn find_route_violations(&self, out: &mut Vec<Violation>) {
        let mut rebuilt: BTreeMap<PlaceId, BTreeSet<RouteId>> = BTreeMap::new();
        for route in self.routes.values() {
            rebuilt.entry(route.a).or_default().insert(route.id);
            rebuilt.entry(route.b).or_default().insert(route.id);
            let ends_exist =
                self.places.contains_key(&route.a) && self.places.contains_key(&route.b);
            if !ends_exist || route.a == route.b || self.catalog.mode(route.mode).is_err() {
                out.push(Violation::new(
                    Rule::ReferencesResolve,
                    format!(
                        "{} does not join two known places by a known mode",
                        route.id
                    ),
                ));
            }
            if route.length.0 == 0 {
                out.push(Violation::new(
                    Rule::NoEmptyRecords,
                    format!("{} has no length", route.id),
                ));
            }
            if self.route_keys.get(&route.key) != Some(&route.id) {
                out.push(Violation::new(
                    Rule::IndexesAgree,
                    format!("key {:?} does not lead back to {}", route.key, route.id),
                ));
            }
        }
        if rebuilt != self.routes_at || self.route_keys.len() != self.routes.len() {
            out.push(Violation::new(
                Rule::IndexesAgree,
                "the route lookups do not match the routes".to_string(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_time_rounds_up_and_distance_covered_rounds_down() {
        // 10 km at 1.4 m/s is 7,142.86 seconds.
        assert_eq!(
            travel_time(Distance(10_000), Speed(1_400)).unwrap(),
            Span(7_143)
        );
        assert_eq!(distance_covered(Speed(1_400), Span(7_142)), Distance(9_998));
        assert_eq!(
            distance_covered(Speed(1_400), Span(7_143)),
            Distance(10_000)
        );
        assert!(travel_time(Distance(1), Speed(0)).is_err());
        assert_eq!(
            travel_time(Distance(u64::MAX), Speed(1)),
            Err(SimError::Overflow)
        );
    }
}
