//! The map generator: sites kept apart, links that join everything and
//! never cross, and ground divided among seats.

use adona_sim::layout::{Layout, LayoutSpec, Seat};
use adona_sim::ledger::Share;
use adona_sim::limits::{Limits, Resource};
use adona_sim::places::Position;
use adona_sim::routes::Distance;
use adona_sim::time::Calendar;
use adona_sim::{SimError, WorldBuilder};
use std::collections::BTreeSet;

const KM: u64 = 1_000;

fn builder(seed: u64) -> WorldBuilder {
    let calendar = Calendar::new(86_400, 365).expect("a plain calendar");
    WorldBuilder::new(seed, calendar)
}

/// 150 sites on 1,000 km by 800 km, none within 30 km of another.
fn country(loops: Share) -> LayoutSpec {
    LayoutSpec {
        sites: 150,
        width: 1_000 * KM,
        height: 800 * KM,
        spacing: 30 * KM,
        loops,
        tries: 64,
        variant: 0,
    }
}

fn lay_out(seed: u64, spec: &LayoutSpec) -> Layout {
    builder(seed).lay_out(spec).expect("the map fits")
}

fn squared(a: Position, b: Position) -> i128 {
    let (dx, dy) = (i128::from(a.x - b.x), i128::from(a.y - b.y));
    dx * dx + dy * dy
}

/// Which side of the line from `a` to `b` the point `c` is on.
fn side(a: Position, b: Position, c: Position) -> i128 {
    let cross = i128::from(b.x - a.x) * i128::from(c.y - a.y)
        - i128::from(b.y - a.y) * i128::from(c.x - a.x);
    cross.signum()
}

/// True if the two stretches of road cross anywhere but at a shared end.
fn cross(a: Position, b: Position, c: Position, d: Position) -> bool {
    side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0
}

#[test]
fn the_same_seed_lays_out_the_same_map() {
    let spec = country(Share(5_000));
    let first = lay_out(11, &spec);
    assert_eq!(first, lay_out(11, &spec));
    assert_ne!(first.sites(), lay_out(12, &spec).sites());

    let other = LayoutSpec { variant: 1, ..spec };
    assert_ne!(first.sites(), lay_out(11, &other).sites());
}

#[test]
fn sites_are_on_the_map_and_kept_apart() {
    for seed in 0..5 {
        let spec = country(Share::NONE);
        let map = lay_out(seed, &spec);
        assert_eq!(map.sites().len(), 150);
        let apart = i128::from(spec.spacing) * i128::from(spec.spacing);
        for (number, site) in map.sites().iter().enumerate() {
            assert!((0..spec.width as i64).contains(&site.x));
            assert!((0..spec.height as i64).contains(&site.y));
            for other in &map.sites()[..number] {
                assert!(squared(*site, *other) >= apart, "seed {seed}");
            }
        }
    }
}

#[test]
fn every_site_is_joined_and_no_two_links_cross() {
    for seed in 0..8 {
        let map = lay_out(seed, &country(Share::ALL));
        let sites = map.sites();

        let far = map.distances(&[0]);
        assert!(far.iter().all(Option::is_some), "seed {seed}");

        let mut seen: BTreeSet<(usize, usize)> = BTreeSet::new();
        for link in map.links() {
            assert!(link.a < link.b);
            assert!(seen.insert((link.a, link.b)), "a link is listed twice");
            // Rounded up to the metre: long enough, and by less than one.
            let exact = squared(sites[link.a], sites[link.b]);
            let length = i128::from(link.length.0);
            assert!(length * length >= exact);
            assert!((length - 1) * (length - 1) < exact);
        }
        for (number, first) in map.links().iter().enumerate() {
            for second in &map.links()[..number] {
                assert!(
                    !cross(
                        sites[first.a],
                        sites[first.b],
                        sites[second.a],
                        sites[second.b]
                    ),
                    "seed {seed}: {first:?} crosses {second:?}"
                );
            }
        }
    }
}

#[test]
fn loops_decide_how_many_ways_there_are() {
    let bare = lay_out(4, &country(Share::NONE));
    let some = lay_out(4, &country(Share(5_000)));
    let full = lay_out(4, &country(Share::ALL));

    // Joining 150 sites takes 149 links and no fewer; with no loops asked
    // for that is all there is.
    assert_eq!(bare.links().len(), 149);
    assert!(some.links().len() > bare.links().len());
    assert!(full.links().len() > some.links().len());
    // The dense net is still a road map, not every site joined to every
    // other: a flat net has fewer than three links a site.
    assert!(full.links().len() < 3 * 150);

    // The same sites either way, and every link of the sparser map is in
    // the denser one.
    assert_eq!(bare.sites(), full.sites());
    let dense: BTreeSet<(usize, usize)> = full.links().iter().map(|l| (l.a, l.b)).collect();
    assert!(bare.links().iter().all(|l| dense.contains(&(l.a, l.b))));
    assert!(some.links().iter().all(|l| dense.contains(&(l.a, l.b))));

    // More ways never make a journey longer.
    let (short, long) = (full.distances(&[0]), bare.distances(&[0]));
    assert!(short.iter().zip(&long).all(|(a, b)| a <= b));
    assert!(short.iter().zip(&long).any(|(a, b)| a < b));
}

#[test]
fn a_few_far_flung_sites_are_still_joined() {
    // Twelve sites on a huge map: the nearest neighbour is far beyond the
    // spacing, so the search has to widen to find it.
    let spec = LayoutSpec {
        sites: 12,
        width: 5_000 * KM,
        height: 5_000 * KM,
        spacing: KM,
        loops: Share::ALL,
        tries: 8,
        variant: 0,
    };
    for seed in 0..5 {
        let map = lay_out(seed, &spec);
        assert!(map.distances(&[0]).iter().all(Option::is_some));
        assert!(map.links().len() >= 11);
    }
    let one = LayoutSpec { sites: 1, ..spec };
    assert!(lay_out(1, &one).links().is_empty());
    let none = LayoutSpec { sites: 0, ..spec };
    assert!(lay_out(1, &none).sites().is_empty());
}

#[test]
fn a_map_that_cannot_be_laid_out_is_refused() {
    let crowded = LayoutSpec {
        sites: 500,
        width: 100 * KM,
        height: 100 * KM,
        spacing: 30 * KM,
        loops: Share::NONE,
        tries: 32,
        variant: 0,
    };
    assert!(matches!(
        builder(1).lay_out(&crowded),
        Err(SimError::InvalidDefinition(_))
    ));
    for broken in [
        LayoutSpec {
            spacing: 0,
            ..country(Share::NONE)
        },
        LayoutSpec {
            width: 0,
            ..country(Share::NONE)
        },
        LayoutSpec {
            height: u64::MAX,
            ..country(Share::NONE)
        },
        LayoutSpec {
            loops: Share(10_001),
            ..country(Share::NONE)
        },
    ] {
        assert!(matches!(
            builder(1).lay_out(&broken),
            Err(SimError::InvalidDefinition(_))
        ));
    }

    // More sites than the world may have places stops before any work.
    let mut small = builder(1);
    small.limits(Limits {
        places: 100,
        ..Limits::default()
    });
    assert_eq!(
        small.lay_out(&country(Share::NONE)),
        Err(SimError::LimitReached {
            what: Resource::Places,
            count: 150,
            limit: 100,
        })
    );
}

#[test]
fn the_nearest_site_to_a_point_is_found() {
    let map = lay_out(3, &country(Share::NONE));
    for point in [
        Position { x: 0, y: 0 },
        Position {
            x: 500_000,
            y: 400_000,
        },
        Position {
            x: 2_000_000,
            y: -5,
        },
    ] {
        let found = map.nearest(point).expect("the map has sites");
        let least = map.sites().iter().map(|site| squared(*site, point)).min();
        assert_eq!(Some(squared(map.sites()[found], point)), least);
    }
}

#[test]
fn seats_spread_out_take_the_ground_nearest_to_them() {
    let map = lay_out(9, &country(Share(6_000)));
    let chosen = map.spread(5, &[]);
    assert_eq!(chosen.len(), 5);
    assert_eq!(chosen.iter().collect::<BTreeSet<_>>().len(), 5);
    assert_eq!(chosen, map.spread(5, &[]));

    // Each seat chosen is the site farthest from those before it, so the
    // seats are farther apart than sites picked without care.
    let gap = |seats: &[usize]| {
        let mut least = u64::MAX;
        for seat in seats {
            let far = map.distances(&[*seat]);
            for other in seats {
                if other != seat {
                    least = least.min(far[*other].expect("joined").0);
                }
            }
        }
        least
    };
    assert!(gap(&chosen) > gap(&[0, 1, 2, 3, 4]));

    // A seat given beforehand is kept clear of.
    let more = map.spread(2, &chosen);
    assert!(more.iter().all(|site| !chosen.contains(site)));

    let seats: Vec<Seat> = chosen
        .iter()
        .map(|site| Seat {
            site: *site,
            reach: None,
            most: None,
            inland: None,
        })
        .collect();
    let regions = map.regions(&seats);
    // With no reach set, all the ground is divided and every seat holds
    // itself.
    assert!(regions.unclaimed().is_empty());
    for (number, seat) in seats.iter().enumerate() {
        assert_eq!(regions.of[seat.site], Some(number));
        assert_eq!(regions.from_seat[seat.site], Some(Distance(0)));
    }
    // Each site fell to the seat it is nearest to by road.
    let by_seat: Vec<_> = chosen.iter().map(|seat| map.distances(&[*seat])).collect();
    for site in 0..map.sites().len() {
        let owner = regions.of[site].expect("divided");
        let least = by_seat.iter().filter_map(|far| far[site]).min();
        assert_eq!(by_seat[owner][site], least);
        assert_eq!(regions.from_seat[site], least);
    }
    // Every region is in one piece: each site but the seat has a
    // neighbour in the same region that is nearer the seat.
    for site in 0..map.sites().len() {
        let (owner, far) = (regions.of[site], regions.from_seat[site]);
        if far == Some(Distance(0)) {
            continue;
        }
        assert!(map
            .beside(site)
            .any(|(other, _)| regions.of[other] == owner && regions.from_seat[other] < far));
    }
    let listed: usize = (0..5).map(|seat| regions.sites_of(seat).len()).sum();
    assert_eq!(listed, map.sites().len());
    assert_eq!(regions.sites_of(0).first(), Some(&chosen[0]));
}

#[test]
fn reach_and_a_cap_leave_ground_unclaimed() {
    let map = lay_out(9, &country(Share(6_000)));
    let chosen = map.spread(4, &[]);
    let seats: Vec<Seat> = chosen
        .iter()
        .enumerate()
        .map(|(number, site)| Seat {
            site: *site,
            reach: Some(Distance(150 * KM)),
            // The first seat may hold only six sites however near more are.
            most: (number == 0).then_some(6),
            inland: None,
        })
        .collect();
    let regions = map.regions(&seats);

    assert!(!regions.unclaimed().is_empty());
    assert!(regions.sites_of(0).len() <= 6);
    for site in 0..map.sites().len() {
        match (regions.of[site], regions.from_seat[site]) {
            (Some(_), Some(far)) => assert!(far <= Distance(150 * KM)),
            (None, None) => {}
            mixed => panic!("site {site} is half claimed: {mixed:?}"),
        }
    }
    let claimed: usize = (0..4).map(|seat| regions.sites_of(seat).len()).sum();
    assert_eq!(claimed + regions.unclaimed().len(), map.sites().len());
}

fn at(x: u64, y: u64) -> Position {
    Position {
        x: (x * KM) as i64,
        y: (y * KM) as i64,
    }
}

/// A box of land from one corner to the opposite one, in kilometres.
fn block(left: u64, top: u64, right: u64, bottom: u64) -> Vec<Position> {
    vec![
        at(left, top),
        at(right, top),
        at(right, bottom),
        at(left, bottom),
    ]
}

/// Sixty sites on the country's map, which is plenty of room on half of
/// it or less.
fn sparse() -> LayoutSpec {
    LayoutSpec {
        sites: 60,
        tries: 400,
        ..country(Share(6_000))
    }
}

#[test]
fn with_no_land_drawn_the_whole_map_is_land() {
    let spec = country(Share(5_000));
    let drawn = builder(11).lay_out_on(&spec, &[]).expect("the map fits");
    assert_eq!(drawn, lay_out(11, &spec));
    assert!(drawn.links().iter().all(|link| !link.by_water));
}

#[test]
fn sites_fall_only_on_drawn_land_and_islands_are_joined_by_water_once() {
    // Two islands with 400 km of sea between them.
    let land = [block(0, 0, 300, 800), block(700, 0, 1_000, 800)];
    for seed in 0..10 {
        let map = builder(seed)
            .lay_out_on(&sparse(), &land)
            .expect("the islands have room");
        let west = |site: usize| map.sites()[site].x < (300 * KM) as i64;
        for site in map.sites() {
            let x = site.x as u64;
            assert!(x < 300 * KM || x > 700 * KM, "a site is in the sea");
        }
        // Each island is joined up by land, and one crossing joins the
        // two: any more would not be needed.
        let crossings: Vec<_> = map.links().iter().filter(|link| link.by_water).collect();
        assert_eq!(crossings.len(), 1, "seed {seed}");
        for link in map.links() {
            assert_eq!(link.by_water, west(link.a) != west(link.b));
        }
        let reached = map.distances(&[0]);
        assert!(reached.iter().all(Option::is_some));
    }
}

#[test]
fn links_go_round_a_bay_and_not_across_it() {
    // Land in the shape of a U: a bay 400 km wide cut 600 km into it
    // from the top.
    let land = [vec![
        at(0, 0),
        at(300, 0),
        at(300, 600),
        at(700, 600),
        at(700, 0),
        at(1_000, 0),
        at(1_000, 800),
        at(0, 800),
    ]];
    let in_bay =
        |x: i64, y: i64| x > (300 * KM) as i64 && x < (700 * KM) as i64 && y < (600 * KM) as i64;
    for seed in 0..10 {
        let map = builder(seed)
            .lay_out_on(&sparse(), &land)
            .expect("the land has room");
        for site in map.sites() {
            assert!(!in_bay(site.x, site.y), "a site is in the bay");
        }
        for link in map.links() {
            assert!(!link.by_water, "the land joins up without a crossing");
            let (a, b) = (map.sites()[link.a], map.sites()[link.b]);
            // No point along the link is in the bay.
            for step in 1..32 {
                let x = a.x + (b.x - a.x) * step / 32;
                let y = a.y + (b.y - a.y) * step / 32;
                assert!(!in_bay(x, y), "seed {seed}: a link crosses the bay");
            }
        }
        let reached = map.distances(&[0]);
        assert!(reached.iter().all(Option::is_some));
    }
}

#[test]
fn a_shore_that_is_not_an_outline_is_refused() {
    let line = [vec![at(0, 0), at(500, 500)]];
    let refused = builder(1).lay_out_on(&sparse(), &line);
    assert!(matches!(refused, Err(SimError::InvalidDefinition(_))));
}

#[test]
fn a_seat_that_keeps_inland_leaves_the_shore_to_others() {
    let land = [block(100, 100, 900, 700)];
    let map = builder(3)
        .lay_out_on(&sparse(), &land)
        .expect("the land has room");
    // The corners of the land are 100 km in from the corners of the map.
    for site in 0..map.sites().len() {
        let at = map.sites()[site];
        let (x, y) = (at.x as u64 / KM, at.y as u64 / KM);
        let nearest = (x - 100).min(900 - x).min(y - 100).min(700 - y);
        let far = map.from_shore(site).expect("the land is drawn");
        assert!(far.0 / KM == nearest || far.0 / KM + 1 == nearest);
    }
    let middle = map.nearest(at(500, 400)).expect("there are sites");
    let seat = |inland| Seat {
        site: middle,
        reach: None,
        most: None,
        inland,
    };
    let all = map.regions(&[seat(None)]);
    assert!(all.unclaimed().is_empty());
    let inner = map.regions(&[seat(Some(Distance(120 * KM)))]);
    assert!(!inner.unclaimed().is_empty());
    for site in inner.sites_of(0) {
        let far = map.from_shore(site).expect("the land is drawn");
        assert!(site == middle || far >= Distance(120 * KM));
    }
    for site in inner.unclaimed() {
        // Left out for being near the shore, or for having no way to
        // the seat that keeps clear of it.
        let far = map.from_shore(site).expect("the land is drawn");
        let cut_off = map.beside(site).all(|(other, _)| inner.of[other].is_none());
        assert!(far < Distance(120 * KM) || cut_off);
    }
}
