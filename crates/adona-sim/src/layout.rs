//! Laying a map out from a seed.
//!
//! A scenario without a hand-drawn map still needs somewhere for things to
//! be. This module makes the bare bones of one: where the sites are and
//! which of them are joined. It says nothing about what a site is. Whether
//! a point becomes a city, a mine or empty ground, who holds it and what a
//! link is travelled by are for the scenario to decide when it turns the
//! layout into places and routes through the [`WorldBuilder`].
//!
//! Three things are worked out here because they depend on the shape of
//! the map and nothing else:
//!
//! - **Sites** are scattered so that no two are closer than a set spacing.
//!   A map may be given its land as drawn outlines, and then sites fall
//!   only inside them.
//! - **Links** always join every site to every other, by the shortest
//!   set of links that can, and then add as many of the remaining
//!   short-cuts as the scenario asks for. On a map that is all land no
//!   two links ever cross. On a drawn map a link keeps to the land
//!   wherever the land can join the sites by itself, and the few that
//!   have to leave it, to reach an island or pass a strait too narrow
//!   for a site, are marked as being by water.
//! - **Regions** divide the sites among a number of seats by distance
//!   along the links, so each seat gets the ground nearest to it, in one
//!   piece. A seat's reach can be capped, which leaves the ground between
//!   regions belonging to nobody.
//!
//! All of it is whole-number arithmetic on the world's [`Dice`], so the
//! same seed gives the same map on every machine.

use crate::build::WorldBuilder;
use crate::dice::Dice;
use crate::ledger::Share;
use crate::limits::Resource;
use crate::places::Position;
use crate::routes::Distance;
use crate::SimError;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// The widest or tallest a map may be, in metres. Keeps every squared
/// distance worked out here, including those between doubled coordinates,
/// inside 128 bits.
pub const WIDEST: u64 = 1 << 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutSpec {
    /// How many sites to place.
    pub sites: u32,
    /// The size of the map in metres. Sites lie from zero up to, but not
    /// at, these.
    pub width: u64,
    pub height: u64,
    /// No two sites are nearer to one another than this, in metres.
    pub spacing: u64,
    /// How many of the short-cuts between neighbouring sites to keep, on
    /// top of the links needed to join every site. None of them gives a
    /// map where there is only ever one way between two sites; all of
    /// them gives a dense net.
    #[serde(default)]
    pub loops: Share,
    /// How many spots to try for one site before giving the map up as too
    /// crowded.
    pub tries: u32,
    /// A different number here gives a different map from the same seed,
    /// without changing any other roll the world makes.
    #[serde(default)]
    pub variant: u64,
}

/// Two sites joined, by their numbers in the layout, lower first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    /// The straight-line distance between them, rounded up to the metre.
    /// A road or a sea lane along the link is at least this long.
    pub length: Distance,
    /// True if the straight line between them leaves the land of a drawn
    /// map. There are only as many of these as it takes to join up what
    /// the land alone leaves apart.
    #[serde(default)]
    pub by_water: bool,
}

/// A seat that ground is divided among: a site, and how far its region
/// may spread from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    pub site: usize,
    /// The farthest along the links a site may be and still belong to
    /// this seat. `None` means as far as the ground goes.
    #[serde(default)]
    pub reach: Option<Distance>,
    /// The most sites this seat's region may hold, the seat included.
    /// `None` means no cap.
    #[serde(default)]
    pub most: Option<usize>,
    /// How far from the shore of a drawn map a site must be to belong to
    /// this seat, the seat's own site excepted. `None` means the region
    /// may run down to the sea. On a map with no land drawn there is no
    /// shore and this does nothing.
    #[serde(default)]
    pub inland: Option<Distance>,
}

/// The ground divided among seats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Regions {
    /// For each site, which seat it fell to, by the seat's place in the
    /// list given. `None` for ground no seat reached.
    pub of: Vec<Option<usize>>,
    /// For each site that fell to a seat, how far it is from that seat
    /// along the links.
    pub from_seat: Vec<Option<Distance>>,
}

impl Regions {
    /// The sites of one seat's region, nearest the seat first.
    pub fn sites_of(&self, seat: usize) -> Vec<usize> {
        let mut sites: Vec<(Distance, usize)> = Vec::new();
        for (site, owner) in self.of.iter().enumerate() {
            if *owner == Some(seat) {
                let far = self.from_seat.get(site).copied().flatten();
                sites.push((far.unwrap_or_default(), site));
            }
        }
        sites.sort_unstable();
        sites.into_iter().map(|(_, site)| site).collect()
    }

    /// The sites no seat reached, in site order.
    pub fn unclaimed(&self) -> Vec<usize> {
        let free = self.of.iter().enumerate();
        free.filter(|(_, owner)| owner.is_none())
            .map(|(site, _)| site)
            .collect()
    }
}

/// Where the sites of a map are and how they are joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    sites: Vec<Position>,
    links: Vec<Link>,
    /// For each site, the sites it is linked to and how far each is.
    /// Built once so that finding a way never searches the list of links.
    beside: Vec<Vec<(usize, u64)>>,
    /// For each site, how far it is from the nearest shore. Empty on a
    /// map with no land drawn.
    from_shore: Vec<Distance>,
}

/// A point with whole, non-negative coordinates, as the generator works
/// with them before they become [`Position`]s.
type Point = (u64, u64);

fn squared_distance(a: Point, b: Point) -> u128 {
    // Coordinates are below WIDEST, so each difference squared is below
    // 2^120 and their sum fits with room to spare.
    let dx = u128::from(a.0.abs_diff(b.0));
    let dy = u128::from(a.1.abs_diff(b.1));
    dx * dx + dy * dy
}

/// The square root rounded up, so a link is never shorter than the ground
/// it covers.
fn root_up(squared: u128) -> u64 {
    let floor = squared.isqrt();
    let root = if floor * floor == squared {
        floor
    } else {
        floor + 1
    };
    // The root of a squared distance between points below WIDEST is below
    // 2^61.
    u64::try_from(root).unwrap_or(u64::MAX)
}

/// Sites sorted into square cells, so that "what is near here" looks at
/// nine cells and not at the whole map.
struct Grid {
    cell: u64,
    cells: BTreeMap<Point, Vec<usize>>,
}

impl Grid {
    fn new(cell: u64) -> Grid {
        Grid {
            cell: cell.max(1),
            cells: BTreeMap::new(),
        }
    }

    fn cell_of(&self, point: Point) -> Point {
        (point.0 / self.cell, point.1 / self.cell)
    }

    fn insert(&mut self, site: usize, point: Point) {
        self.cells
            .entry(self.cell_of(point))
            .or_default()
            .push(site);
    }

    /// Every site in the cell holding `point` and the eight around it:
    /// all sites within one cell's width of the point, and some beyond.
    fn around(&self, point: Point) -> impl Iterator<Item = usize> + '_ {
        let (cx, cy) = self.cell_of(point);
        let columns = cx.saturating_sub(1)..=cx.saturating_add(1);
        columns.flat_map(move |x| {
            let rows = cy.saturating_sub(1)..=cy.saturating_add(1);
            rows.filter_map(move |y| self.cells.get(&(x, y)))
                .flatten()
                .copied()
        })
    }
}

/// Which group of joined-up sites each site is in, for telling whether a
/// link would join two groups or only close a loop.
struct Groups {
    parent: Vec<usize>,
    count: usize,
}

impl Groups {
    fn new(sites: usize) -> Groups {
        Groups {
            parent: (0..sites).collect(),
            count: sites,
        }
    }

    fn find(&mut self, mut site: usize) -> usize {
        while self.parent[site] != site {
            // Point each site visited at its grandparent, so the chains
            // stay short without a second pass.
            self.parent[site] = self.parent[self.parent[site]];
            site = self.parent[site];
        }
        site
    }

    /// Joins the groups of `a` and `b`. False if they were already one.
    fn join(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return false;
        }
        // The lower number leads, so the result does not depend on the
        // order the links were tried in.
        let (low, high) = (a.min(b), a.max(b));
        self.parent[high] = low;
        self.count -= 1;
        true
    }
}

/// A corner of a shore or a site, widened so that the products below
/// cannot overflow: every coordinate is at most WIDEST, so a difference
/// is below 2^61 and a product of two below 2^122.
type Wide = (i128, i128);

fn wide(point: Point) -> Wide {
    (i128::from(point.0), i128::from(point.1))
}

fn corner(position: Position) -> Wide {
    (i128::from(position.x), i128::from(position.y))
}

/// Which way the path from `a` through `b` to `c` turns: positive one
/// way, negative the other, zero if the three are in line.
fn turn(a: Wide, b: Wide, c: Wide) -> i128 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// For three points in line: whether `c` lies within the stretch from
/// `a` to `b`.
fn along(a: Wide, b: Wide, c: Wide) -> bool {
    a.0.min(b.0) <= c.0 && c.0 <= a.0.max(b.0) && a.1.min(b.1) <= c.1 && c.1 <= a.1.max(b.1)
}

/// True if the line from `a` to `b` and the line from `c` to `d` have
/// any point in common. Touching counts, so a link that only grazes a
/// headland is still taken to leave the land.
fn meet(a: Wide, b: Wide, c: Wide, d: Wide) -> bool {
    let (ta, tb) = (turn(c, d, a), turn(c, d, b));
    let (tc, td) = (turn(a, b, c), turn(a, b, d));
    let apart = |one: i128, other: i128| (one > 0 && other < 0) || (one < 0 && other > 0);
    if apart(ta, tb) && apart(tc, td) {
        return true;
    }
    (ta == 0 && along(c, d, a))
        || (tb == 0 && along(c, d, b))
        || (tc == 0 && along(a, b, c))
        || (td == 0 && along(a, b, d))
}

/// True if `point` is inside the closed outline `shore`: a line drawn
/// from the point to the edge of the map crosses the outline an odd
/// number of times.
fn inside(shore: &[Position], point: Point) -> bool {
    let (x, y) = wide(point);
    let mut within = false;
    let Some(last) = shore.last() else {
        return false;
    };
    let mut from = corner(*last);
    for position in shore {
        let to = corner(*position);
        if (from.1 > y) != (to.1 > y) {
            // Is the point short of where this edge passes its height?
            // Compared without dividing, so nothing is rounded.
            let reached = (x - from.0) * (to.1 - from.1);
            let needed = (to.0 - from.0) * (y - from.1);
            let short = if to.1 > from.1 {
                reached < needed
            } else {
                reached > needed
            };
            if short {
                within = !within;
            }
        }
        from = to;
    }
    within
}

/// Which of the outlines a point is inside, the first if several
/// overlap. `None` for a point in the water.
fn landmass(land: &[Vec<Position>], point: Point) -> Option<usize> {
    land.iter().position(|shore| inside(shore, point))
}

/// True if the straight line between two points meets any shore.
fn leaves_land(land: &[Vec<Position>], a: Point, b: Point) -> bool {
    let (a, b) = (wide(a), wide(b));
    land.iter().any(|shore| {
        let Some(last) = shore.last() else {
            return false;
        };
        let mut from = corner(*last);
        shore.iter().any(|position| {
            let to = corner(*position);
            let met = meet(a, b, from, to);
            from = to;
            met
        })
    })
}

/// How far a point is from the nearest shore, rounded down to the metre.
fn to_shore(land: &[Vec<Position>], point: Point) -> Distance {
    let at = wide(point);
    let mut least: Option<u128> = None;
    for shore in land {
        let Some(last) = shore.last() else { continue };
        let mut from = corner(*last);
        for position in shore {
            let to = corner(*position);
            let (ex, ey) = (to.0 - from.0, to.1 - from.1);
            let (px, py) = (at.0 - from.0, at.1 - from.1);
            // How far along the edge the point comes level with it,
            // measured against the edge's own length squared.
            let level = px * ex + py * ey;
            let length_squared = ex * ex + ey * ey;
            let squared = |x: i128, y: i128| (x * x + y * y).unsigned_abs();
            let far = if level <= 0 || length_squared == 0 {
                squared(px, py).isqrt()
            } else if level >= length_squared {
                squared(at.0 - to.0, at.1 - to.1).isqrt()
            } else {
                // Level with the middle of the edge: the area of the
                // parallelogram the two make, over the edge's length.
                let area = (ex * py - ey * px).unsigned_abs();
                area / length_squared.unsigned_abs().isqrt().max(1)
            };
            least = Some(least.map_or(far, |nearest| nearest.min(far)));
            from = to;
        }
    }
    Distance(u64::try_from(least.unwrap_or(0)).unwrap_or(u64::MAX))
}

/// The sites, and for each the landmass it is on. With no land drawn
/// every site is on the one landmass the whole map is.
fn scatter(
    dice: Dice,
    spec: &LayoutSpec,
    land: &[Vec<Position>],
) -> Result<(Vec<Point>, Vec<usize>), SimError> {
    let mut points: Vec<Point> = Vec::new();
    let mut homes: Vec<usize> = Vec::new();
    let mut grid = Grid::new(spec.spacing);
    let apart = u128::from(spec.spacing) * u128::from(spec.spacing);
    for site in 0..u64::from(spec.sites) {
        let mut placed = None;
        for attempt in 0..u64::from(spec.tries) {
            let keys = [spec.variant, site, attempt];
            let point = (
                dice.below("layout.x", &keys, spec.width),
                dice.below("layout.y", &keys, spec.height),
            );
            let home = if land.is_empty() {
                Some(0)
            } else {
                landmass(land, point)
            };
            let Some(home) = home else { continue };
            let crowded = grid
                .around(point)
                .any(|other| squared_distance(points[other], point) < apart);
            if !crowded {
                placed = Some((point, home));
                break;
            }
        }
        let (point, home) = placed.ok_or(SimError::InvalidDefinition(
            "the map has no room for this many sites this far apart",
        ))?;
        grid.insert(points.len(), point);
        points.push(point);
        homes.push(home);
    }
    Ok((points, homes))
}

/// True if any third site lies on or inside the circle that has the line
/// from `a` to `b` as its diameter. A link with nothing in that circle
/// cannot cross another such link, which is what keeps the map flat.
fn overlooked(points: &[Point], grid: &Grid, a: usize, b: usize, squared: u128) -> bool {
    let (pa, pb) = (points[a], points[b]);
    // Work in doubled coordinates so the midpoint needs no halving.
    let mid2 = (pa.0 + pb.0, pa.1 + pb.1);
    let mid = (mid2.0 / 2, mid2.1 / 2);
    grid.around(mid).any(|c| {
        if c == a || c == b {
            return false;
        }
        let pc = (points[c].0 * 2, points[c].1 * 2);
        // |2c - (a + b)| <= |a - b| is |c - mid| <= |a - b| / 2.
        squared_distance(pc, mid2) <= squared
    })
}

/// Works out the links: the shortest set that joins every site, plus the
/// share of the remaining uncrossed short-cuts the spec asks for.
fn join_up(
    dice: Dice,
    spec: &LayoutSpec,
    points: &[Point],
    homes: &[usize],
    land: &[Vec<Position>],
) -> Vec<Link> {
    let mut links: Vec<Link> = Vec::new();
    if points.len() < 2 {
        return links;
    }
    // Links that keep to the land cannot do more than join each landmass
    // to itself, so that is all that is waited for before the water is
    // crossed.
    let landmasses = homes.iter().collect::<BTreeSet<_>>().len().max(1);
    // Look for neighbours within a reach that starts small and doubles
    // until the sites all join up. On an evenly scattered map that takes
    // a round or two and looks at a handful of neighbours per site; only
    // a map of far-flung clusters makes it look wider.
    let mut reach = spec.spacing.saturating_mul(2).max(1);
    loop {
        let mut grid = Grid::new(reach);
        for (site, point) in points.iter().enumerate() {
            grid.insert(site, *point);
        }
        let within = u128::from(reach) * u128::from(reach);
        let mut pairs: Vec<(u128, usize, usize)> = Vec::new();
        let mut over_water: Vec<(u128, usize, usize)> = Vec::new();
        for (a, point) in points.iter().enumerate() {
            for b in grid.around(*point) {
                if b <= a {
                    continue;
                }
                let squared = squared_distance(*point, points[b]);
                if squared > within {
                    continue;
                }
                let wet = !land.is_empty()
                    && (homes[a] != homes[b] || leaves_land(land, *point, points[b]));
                if wet {
                    over_water.push((squared, a, b));
                } else {
                    pairs.push((squared, a, b));
                }
            }
        }
        // Shortest first, and by site number among equals, so the choice
        // of links never depends on the order the grid gave them in.
        pairs.sort_unstable();
        over_water.sort_unstable();

        let mut groups = Groups::new(points.len());
        let mut spare: Vec<(u128, usize, usize)> = Vec::new();
        links.clear();
        for (squared, a, b) in pairs {
            if groups.join(a, b) {
                links.push(Link {
                    a,
                    b,
                    length: Distance(root_up(squared)),
                    by_water: false,
                });
            } else {
                spare.push((squared, a, b));
            }
        }
        // Past the whole map's diagonal every pair has been looked at, so
        // the sites cannot fail to be joined; the test is there so that
        // the loop is seen to end.
        let whole_map = reach >= spec.width.max(spec.height).saturating_mul(2);
        if groups.count > landmasses && !whole_map {
            reach = reach.saturating_mul(2);
            continue;
        }
        // What the land leaves apart is joined across the water, by the
        // shortest crossings and no more of them than it takes.
        for (squared, a, b) in over_water {
            if groups.join(a, b) {
                links.push(Link {
                    a,
                    b,
                    length: Distance(root_up(squared)),
                    by_water: true,
                });
            }
        }
        if groups.count > 1 && !whole_map {
            reach = reach.saturating_mul(2);
            continue;
        }

        for (squared, a, b) in spare {
            let keys = [spec.variant, a as u64, b as u64];
            let wanted = dice.chance(
                "layout.loop",
                &keys,
                u64::from(spec.loops.0),
                u64::from(Share::ALL.0),
            );
            if wanted && !overlooked(points, &grid, a, b, squared) {
                links.push(Link {
                    a,
                    b,
                    length: Distance(root_up(squared)),
                    by_water: false,
                });
            }
        }
        links.sort_unstable_by_key(|link| (link.a, link.b));
        return links;
    }
}

impl Layout {
    fn generate(dice: Dice, spec: &LayoutSpec, land: &[Vec<Position>]) -> Result<Layout, SimError> {
        if spec.width == 0 || spec.height == 0 {
            return Err(SimError::InvalidDefinition("a map needs a size"));
        }
        if spec.width > WIDEST || spec.height > WIDEST {
            return Err(SimError::InvalidDefinition("the map is too large"));
        }
        if spec.spacing == 0 {
            return Err(SimError::InvalidDefinition(
                "sites must be kept some distance apart",
            ));
        }
        if !spec.loops.is_valid() {
            return Err(SimError::InvalidDefinition(
                "a share cannot be more than the whole",
            ));
        }
        for shore in land {
            // WIDEST is far inside an i64.
            let most = i64::try_from(WIDEST).unwrap_or(i64::MAX);
            let on_map = |at: &Position| (0..=most).contains(&at.x) && (0..=most).contains(&at.y);
            if shore.len() < 3 || !shore.iter().all(on_map) {
                return Err(SimError::InvalidDefinition(
                    "a shore needs at least three corners, none of them off the map",
                ));
            }
        }
        let (points, homes) = scatter(dice, spec, land)?;
        let links = join_up(dice, spec, &points, &homes, land);
        let mut beside: Vec<Vec<(usize, u64)>> = vec![Vec::new(); points.len()];
        for link in &links {
            beside[link.a].push((link.b, link.length.0));
            beside[link.b].push((link.a, link.length.0));
        }
        let from_shore = if land.is_empty() {
            Vec::new()
        } else {
            let far = |point: &Point| to_shore(land, *point);
            points.iter().map(far).collect()
        };
        let sites = points
            .into_iter()
            .map(|(x, y)| {
                // Both are below WIDEST, which is well inside an i64.
                Position {
                    x: i64::try_from(x).unwrap_or(i64::MAX),
                    y: i64::try_from(y).unwrap_or(i64::MAX),
                }
            })
            .collect();
        Ok(Layout {
            sites,
            links,
            beside,
            from_shore,
        })
    }

    /// Where each site is. A site's number is its place in this list.
    pub fn sites(&self) -> &[Position] {
        &self.sites
    }

    /// Every link, each once, in order of the sites it joins.
    pub fn links(&self) -> &[Link] {
        &self.links
    }

    /// How far a site is from the nearest shore. `None` on a map with no
    /// land drawn, and for a site that is not on the map.
    pub fn from_shore(&self, site: usize) -> Option<Distance> {
        self.from_shore.get(site).copied()
    }

    /// The sites linked to `site` and how far each is.
    pub fn beside(&self, site: usize) -> impl Iterator<Item = (usize, Distance)> + '_ {
        self.beside
            .get(site)
            .into_iter()
            .flatten()
            .map(|(other, length)| (*other, Distance(*length)))
    }

    /// The site nearest to a point on the map, and the lowest-numbered of
    /// those if several are equally near. Lets a scenario say "the seat in
    /// the north-west" without knowing where the dice put the sites.
    pub fn nearest(&self, to: Position) -> Option<usize> {
        self.nearest_free(to, &BTreeSet::new())
    }

    /// As [`Layout::nearest`], passing over the sites in `taken`.
    pub fn nearest_free(&self, to: Position, taken: &BTreeSet<usize>) -> Option<usize> {
        let mut best: Option<(u128, usize)> = None;
        for (site, position) in self.sites.iter().enumerate() {
            if taken.contains(&site) {
                continue;
            }
            let dx = u128::from(position.x.abs_diff(to.x));
            let dy = u128::from(position.y.abs_diff(to.y));
            // A point far off the map could overflow the squares, so it
            // is compared by a distance that saturates instead.
            let squared = dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy));
            if best.is_none_or(|(least, _)| squared < least) {
                best = Some((squared, site));
            }
        }
        best.map(|(_, site)| site)
    }

    /// How far every site is along the links from the nearest of `from`.
    /// `None` for a site that cannot be reached, which on a generated
    /// layout happens only when `from` is empty.
    pub fn distances(&self, from: &[usize]) -> Vec<Option<Distance>> {
        let mut found: Vec<Option<Distance>> = vec![None; self.sites.len()];
        let mut due: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::new();
        for site in from {
            if *site < self.sites.len() {
                due.push(Reverse((0, *site)));
            }
        }
        while let Some(Reverse((far, site))) = due.pop() {
            if found[site].is_some() {
                continue;
            }
            found[site] = Some(Distance(far));
            for (other, length) in &self.beside[site] {
                if found[*other].is_none() {
                    due.push(Reverse((far.saturating_add(*length), *other)));
                }
            }
        }
        found
    }

    /// Picks `count` more sites that are as far from one another, and
    /// from the sites in `taken`, as the links allow: each one is the
    /// site farthest from everything chosen before it. For seats that
    /// should start with room around them. Returns fewer than `count`
    /// only when the map runs out of sites.
    pub fn spread(&self, count: usize, taken: &[usize]) -> Vec<usize> {
        let mut chosen: Vec<usize> = Vec::new();
        let mut all: Vec<usize> = taken.to_vec();
        let mut used: BTreeSet<usize> = taken.iter().copied().collect();
        while chosen.len() < count && used.len() < self.sites.len() {
            // With nothing chosen yet, measuring from site 0 finds a site
            // on the rim of the map to start from. Site 0 itself is not
            // thereby chosen.
            let origin = [0];
            let from: &[usize] = if all.is_empty() { &origin } else { &all };
            let far = self.distances(from);
            let mut best: Option<(Distance, usize)> = None;
            for (site, distance) in far.iter().enumerate() {
                let Some(distance) = distance else { continue };
                if used.contains(&site) {
                    continue;
                }
                if best.is_none_or(|(most, _)| *distance > most) {
                    best = Some((*distance, site));
                }
            }
            let Some((_, site)) = best else { break };
            chosen.push(site);
            all.push(site);
            used.insert(site);
        }
        chosen
    }

    /// Divides the sites among `seats` by distance along the links. Each
    /// site falls to the seat it is nearest to, as long as that seat's
    /// reach and its cap on sites allow; among seats equally near, the
    /// one listed first. A region never passes through another seat's
    /// ground, so every region is in one piece.
    pub fn regions(&self, seats: &[Seat]) -> Regions {
        let mut of: Vec<Option<usize>> = vec![None; self.sites.len()];
        let mut from_seat: Vec<Option<Distance>> = vec![None; self.sites.len()];
        let mut held: Vec<usize> = vec![0; seats.len()];
        let mut due: BinaryHeap<Reverse<(u64, usize, usize)>> = BinaryHeap::new();
        for (number, seat) in seats.iter().enumerate() {
            if seat.site < self.sites.len() {
                due.push(Reverse((0, number, seat.site)));
            }
        }
        while let Some(Reverse((far, number, site))) = due.pop() {
            if of[site].is_some() {
                continue;
            }
            let seat = &seats[number];
            if seat.most.is_some_and(|most| held[number] >= most) {
                continue;
            }
            of[site] = Some(number);
            from_seat[site] = Some(Distance(far));
            held[number] = held[number].saturating_add(1);
            for (other, length) in &self.beside[site] {
                let onward = far.saturating_add(*length);
                let in_reach = seat.reach.is_none_or(|reach| onward <= reach.0);
                let dry_enough = match (seat.inland, self.from_shore.get(*other)) {
                    (Some(inland), Some(shore)) => *shore >= inland,
                    _ => true,
                };
                if of[*other].is_none() && in_reach && dry_enough {
                    due.push(Reverse((onward, number, *other)));
                }
            }
        }
        Regions { of, from_seat }
    }
}

impl WorldBuilder {
    /// Lays a map out from the world's seed. Nothing is added to the
    /// world: the layout is a plan, and the scenario makes places and
    /// routes of it as it sees fit.
    ///
    /// A layout with more sites than the world has room for places is
    /// refused before any work is done, so a mistyped number in a data
    /// file cannot fill the machine's memory.
    pub fn lay_out(&self, spec: &LayoutSpec) -> Result<Layout, SimError> {
        self.lay_out_on(spec, &[])
    }

    /// As [`WorldBuilder::lay_out`], on land that has been drawn. Each
    /// outline in `land` is the shore of one landmass, as its corners in
    /// order round it, either way. Sites fall only inside an outline, and
    /// with none given the whole map is land. An outline says where land
    /// is and nothing about what the land is like.
    pub fn lay_out_on(
        &self,
        spec: &LayoutSpec,
        land: &[Vec<Position>],
    ) -> Result<Layout, SimError> {
        let world = self.world();
        let limit = world.limits().of(Resource::Places);
        let count = world
            .count(Resource::Places)
            .saturating_add(u64::from(spec.sites));
        if count > limit {
            return Err(SimError::LimitReached {
                what: Resource::Places,
                count,
                limit,
            });
        }
        Layout::generate(world.dice(), spec, land)
    }
}
