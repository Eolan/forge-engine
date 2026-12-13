//! The residents' lights (D-060 step 3): who is at home and awake at the hour, household by
//! household, so each flat's windows light by what its people are doing, not by a share of the
//! hour (the owner: "lit windows from the people living there"). Each occupied flat holds one
//! household, and an empty one stays dark. Offices light by the working day (`office_lights`).

use forge_procgen::city::CityPlan;
use forge_procgen::city::geom;
use forge_procgen::city::mass::Mass;
use forge_procgen::city::rooms::RoomKind;
use forge_procgen::city::structure::Structure;
use forge_procgen::city::units::{self, Occupancy, Use};
use forge_sim::population::{self, Mix};
use glam::DVec2;

use crate::crowd::{People, people};

/// The day the windows are lit for: a Tuesday, its Monday evening before counted (the late
/// nights out, the night shifts).
const DAY: u16 = 1;

/// The share of a household's windows lit while it is up after dark: one or two rooms of its home
/// in use, the others dark (D-080 step 2; `research/home-lighting.md`, sections 3.4 and 4.6: 15
/// to 30 % of a street's windows lit at the evening's peak, where 0.55 lit half of them).
const AFTER_DARK: f64 = 0.3;
/// The same by day: a lamp in a dark room, a kitchen at the back.
const BY_DAY: f64 = 0.15;
/// The share of the windows of a household out or asleep that are lit: a lamp left on, a
/// hall light, a sleepless night.
pub const LEFT_ON: f64 = 0.02;
/// How long before the last of a household goes to bed its lights are its bedroom's, hours: the
/// research's "last 30 to 60 minutes".
const TURNING_IN: f64 = 0.75;
/// The share of the homes with someone up whose hall or landing is lit: someone passing, for a
/// minute or five.
pub const PASSING: f64 = 0.06;

/// What a home's household is doing with its lights at the hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evening {
    /// Nobody lives there: dark.
    Empty,
    /// Out or asleep: dark but for a lamp left on.
    Away,
    /// At home and up.
    Up,
    /// At home, up, and in bed within [`TURNING_IN`] hours.
    TurningIn,
}

/// Who is at home and awake at an hour, by mass and household.
pub struct Residents {
    /// Per mass, per household, whether one of its people is at home and awake (empty where
    /// nobody lives or the mass was not asked for).
    awake: Vec<Vec<bool>>,
    /// Per mass, per household, whether it is up now and nobody of it is in [`TURNING_IN`]
    /// hours: its last waking minutes at home.
    turning_in: Vec<Vec<bool>>,
    /// The hour the lights are for, 0 to 24.
    hour: f64,
    /// Per mass, each unit's household: its occupied homes take them in order
    /// ([`units::occupants`]); `None` for an empty home or another use.
    flats: Vec<Vec<Option<u32>>>,
    /// The share of an awake household's windows lit at the hour.
    lamps: f64,
    /// How long it took, seconds.
    pub seconds: f64,
    /// The households asked for, and how many were at home and awake.
    pub households: (usize, usize),
}

impl Residents {
    /// The people of `plan`'s `masses` (`structures`: their units; `holds`: who each holds) in
    /// `mix`'s roles, at home and awake or not at `hour` (0 to 24): those of the masses `near`.
    pub fn new(
        plan: &CityPlan,
        masses: &[Mass],
        structures: &[Structure],
        holds: &[Occupancy],
        mix: &Mix,
        hour: f64,
        near: &[usize],
    ) -> Self {
        let start = std::time::Instant::now();
        let People {
            world,
            population: pop,
            homes,
        } = people(plan, masses, holds, mix, Some(near));
        // The people of each home: one run in the population, home by home.
        let mut first = vec![(usize::MAX, 0); world.places.len()];
        for p in 0..pop.len() {
            let h = &mut first[pop.home[p] as usize];
            if h.0 == usize::MAX {
                h.0 = p;
            }
            h.1 += 1;
        }
        let t = (hour.rem_euclid(24.0) * 3600.0) as u32;
        let later = t + (TURNING_IN * 3600.0) as u32;
        let mut awake = vec![Vec::new(); masses.len()];
        let mut turning_in = vec![Vec::new(); masses.len()];
        let mut flats = vec![Vec::new(); masses.len()];
        let mut households = (0, 0);
        for &m in near {
            let Some(h) = homes[m] else {
                continue;
            };
            let mut up = vec![false; population::households(&world, h) as usize];
            let mut still = up.clone();
            let (from, count) = first[h as usize];
            for p in (from..from + count).filter(|_| from != usize::MAX) {
                let k = population::household_index(&world, &pop, p) as usize;
                if !up[k] && population::home_awake(&world, &pop, p, DAY, t) {
                    up[k] = true;
                }
                if !still[k] && population::home_awake(&world, &pop, p, DAY, later) {
                    still[k] = true;
                }
            }
            households.0 += up.len();
            households.1 += up.iter().filter(|&&a| a).count();
            turning_in[m] = up.iter().zip(&still).map(|(&u, &s)| u && !s).collect();
            awake[m] = up;
            // The occupied homes take the households in order, as the population counts them.
            let s = &structures[m];
            let mut next = 0;
            flats[m] = (0..s.units.len())
                .map(|k| {
                    (units::occupants(s, k) > 0).then(|| {
                        next += 1;
                        next - 1
                    })
                })
                .collect();
        }
        Self {
            awake,
            turning_in,
            hour: hour.rem_euclid(24.0),
            flats,
            lamps: lamps(hour),
            seconds: start.elapsed().as_secs_f64(),
            households,
        }
    }

    /// Whether a window of `s` is lit: by the household of its unit `unit` (an index into its
    /// units; an empty home stays dark), or in the share of the building's households awake
    /// where the window is in no home; `spot` is the window's own draw. `None` where nobody
    /// lives in the building.
    pub fn lit(&self, s: &Structure, unit: Option<usize>, spot: u64) -> Option<bool> {
        self.lit_at(s, unit, spot, self.lamps)
    }

    /// The same in full day, whatever the hour: what a house's lamps follow while the sun is up
    /// ([`daylight`]).
    pub fn lit_by_day(&self, s: &Structure, unit: Option<usize>, spot: u64) -> Option<bool> {
        self.lit_at(s, unit, spot, BY_DAY)
    }

    /// The hour the lights are for, 0 to 24.
    pub fn hour(&self) -> f64 {
        self.hour
    }

    /// What the household of the home `unit` of `s` is doing with its lights: `None` where
    /// nobody lives in the building or the unit is no home.
    pub fn evening(&self, s: &Structure, unit: usize) -> Option<Evening> {
        let m = s.mass as usize;
        let awake = &self.awake[m];
        if awake.is_empty() || !matches!(s.units.get(unit)?.use_, Use::Home(_)) {
            return None;
        }
        let Some(j) = self.flats[m].get(unit).copied().flatten() else {
            return Some(Evening::Empty);
        };
        let j = j as usize % awake.len();
        Some(match (awake[j], self.turning_in[m][j]) {
            (false, _) => Evening::Away,
            (true, true) => Evening::TurningIn,
            (true, false) => Evening::Up,
        })
    }

    /// [`Self::lit`] with `share` of an awake household's windows lit. A window is lit at most
    /// at the share: the day's 0.15 has always counted its 150th draw of a thousand.
    fn lit_at(&self, s: &Structure, unit: Option<usize>, spot: u64, share: f64) -> Option<bool> {
        let m = s.mass as usize;
        let awake = &self.awake[m];
        if awake.is_empty() {
            return None;
        }
        let draw = |shift: u32| ((spot >> shift) % 1000) as f64 / 1000.0;
        let home = unit.filter(|&k| matches!(s.units[k].use_, Use::Home(_)));
        let up = match home {
            Some(k) => match self.flats[m].get(k).copied().flatten() {
                Some(j) => awake[j as usize % awake.len()],
                None => return Some(false),
            },
            None => draw(8) < awake.iter().filter(|&&a| a).count() as f64 / awake.len() as f64,
        };
        Some(if up {
            draw(20) <= share
        } else {
            draw(32) < LEFT_ON
        })
    }
}

/// The share of an awake household's windows lit at `hour` (0 to 24), the sun up from 6 to 18
/// ([`crate::hour_of_day`]): [`AFTER_DARK`] from dusk to dawn, [`BY_DAY`] in full day, between
/// them over the two hours after sunrise and before sunset.
pub fn lamps(hour: f64) -> f64 {
    BY_DAY + (AFTER_DARK - BY_DAY) * (1.0 - daylight(hour))
}

/// How much of the day there is at `hour` (0 to 24), the sun up from 6 to 18: 1 in full day, 0
/// from dusk to dawn, between them over the two hours after sunrise and before sunset.
pub fn daylight(hour: f64) -> f64 {
    ((hour - 6.0) / 2.0)
        .clamp(0.0, 1.0)
        .min(((18.0 - hour) / 2.0).clamp(0.0, 1.0))
}

/// The rooms a household lights after dark, of its home's rooms' `kinds` in their order (D-080
/// step 2; `research/home-lighting.md`, section 3.4): one or two rooms, not a share of them
/// all. `state` is what the household is doing, `hour` runs 0 to 24, `seed` is its own draw.
/// - **Up, from noon to the end of its supper** (20:00 to 21:30 by the household): where it
///   cooks, where it sits in six homes in ten, its dining room in half of those with one.
/// - **Up after it, and in the small hours:** where it sits, and in one home in five a second
///   room: a study, else a bedroom, else where it cooks.
/// - **Up before noon:** where it cooks, a bathroom and a bedroom in four homes in ten each.
/// - **Turning in:** its first bedroom, each other in one in five, a bathroom in one in five.
/// - **Up or turning in:** each landing in [`PASSING`].
/// - **Out or asleep:** each room in [`LEFT_ON`]. **Empty:** none.
///
/// A household sits in its living room, else its salon, else its kitchen, else its first room
/// that is no store, service room, landing or bathroom; it cooks in its kitchen, else where it
/// sits (`RoomKind::Living` is the kitchen of a home without one).
pub fn evening_rooms(state: Evening, hour: f64, kinds: &[RoomKind], seed: u64) -> Vec<bool> {
    let draw =
        |k: u64| (crate::mix(seed ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15)) % 1000) as f64 / 1000.0;
    let first = |kind: RoomKind| kinds.iter().position(|&k| k == kind);
    let sits = first(RoomKind::Living)
        .or(first(RoomKind::Salon))
        .or(first(RoomKind::Kitchen))
        .or_else(|| {
            kinds.iter().position(|k| {
                !matches!(
                    k,
                    RoomKind::Store | RoomKind::Service | RoomKind::Landing | RoomKind::Bathroom
                )
            })
        });
    let cooks = first(RoomKind::Kitchen).or(sits);
    let mut lit = vec![false; kinds.len()];
    let mut light = |room: Option<usize>| {
        if let Some(r) = room {
            lit[r] = true;
        }
    };
    match state {
        Evening::Empty => {}
        Evening::Away => {
            for r in (0..kinds.len()).filter(|&r| draw(16 + r as u64) < LEFT_ON) {
                light(Some(r));
            }
        }
        Evening::TurningIn => {
            let bedrooms = (0..kinds.len()).filter(|&r| kinds[r] == RoomKind::Bedroom);
            for (n, r) in bedrooms.enumerate() {
                if n == 0 || draw(32 + r as u64) < 0.2 {
                    light(Some(r));
                }
            }
            if draw(2) < 0.2 {
                light(first(RoomKind::Bathroom));
            }
            // A home without a bedroom goes to bed where it sits.
            if first(RoomKind::Bedroom).is_none() {
                light(sits);
            }
        }
        Evening::Up => {
            let hour = hour.rem_euclid(24.0);
            if (4.0..12.0).contains(&hour) {
                light(cooks);
                if draw(2) < 0.4 {
                    light(first(RoomKind::Bathroom));
                }
                if draw(3) < 0.4 {
                    light(first(RoomKind::Bedroom));
                }
            } else if hour >= 12.0 && hour < 20.0 + 1.5 * draw(1) {
                light(cooks);
                if draw(4) < 0.5 {
                    light(first(RoomKind::Dining));
                }
                if draw(5) < 0.6 {
                    light(sits);
                }
            } else {
                light(sits);
                if draw(6) < 0.2 {
                    light(
                        first(RoomKind::Study)
                            .or(first(RoomKind::Bedroom))
                            .or(cooks),
                    );
                }
            }
        }
    }
    if matches!(state, Evening::Up | Evening::TurningIn) {
        for r in (0..kinds.len()).filter(|&r| kinds[r] == RoomKind::Landing) {
            if draw(48 + r as u64) < PASSING {
                light(Some(r));
            }
        }
    }
    lit
}

/// The share of a home's open shutters its household closes after dark, by what it is doing and
/// whether the window's room is lit (D-080 step 2; `research/home-lighting.md`, sections 4.3
/// and 8.5, estimates for a summer's night: about half the windows behind closed shutters, and
/// "closed every evening" once the house sleeps). An empty home's stay shut.
pub fn shutters_closed(state: Evening, lit: bool) -> f64 {
    match (state, lit) {
        (Evening::Empty, _) => 0.9,
        (Evening::TurningIn, _) => 0.8,
        (Evening::Away, _) => 0.7,
        (Evening::Up, false) => 0.4,
        (Evening::Up, true) => 0.2,
    }
}

/// Which lamps of a room lit after dark are on: its ceiling light, and its reading lamps (those
/// over a bed's head or a sofa's back; `reading`: it has some). One or two fittings at a time
/// (`research/home-lighting.md`, section 8.3): a bedroom's bedside lamps, its ceiling light on
/// briefly (three evenings in twenty); elsewhere the ceiling light in four evenings in ten,
/// the reading lamps without it and with it half the time. `seed` is the room's own draw.
pub fn evening_fittings(kind: RoomKind, reading: bool, seed: u64) -> (bool, bool) {
    if !reading {
        return (true, false);
    }
    let draw = |k: u64| (crate::mix(seed ^ k) % 1000) as f64 / 1000.0;
    match kind {
        RoomKind::Bedroom => (draw(0xB1) < 0.15, true),
        _ => {
            let ceiling = draw(0xB1) < 0.4;
            (ceiling, !ceiling || draw(0xB2) < 0.5)
        }
    }
}

/// The share of the offices' windows lit at `hour` (0 to 24) on a working day, all estimates:
/// most from 8:00 to 18:00, fewer at lunch, the cleaners in the evening, a few left on all night.
pub fn office_lights(hour: f64) -> f64 {
    const CURVE: [(f64, f64); 12] = [
        (0.0, 0.04),
        (6.0, 0.05),
        (7.0, 0.2),
        (8.0, 0.7),
        (12.0, 0.75),
        (13.0, 0.6),
        (14.0, 0.75),
        (17.0, 0.7),
        (18.0, 0.45),
        (19.0, 0.25),
        (21.0, 0.1),
        (24.0, 0.04),
    ];
    let hour = hour.clamp(0.0, 24.0);
    CURVE
        .windows(2)
        .find(|w| hour <= w[1].0)
        .map_or(CURVE[CURVE.len() - 1].1, |w| {
            let t = (hour - w[0].0) / (w[1].0 - w[0].0);
            w[0].1 + (w[1].1 - w[0].1) * t
        })
}

/// The unit of `s` on `storey` holding `p` (on the plan), an index into its units: a window's,
/// from a point just inside it.
pub fn unit_at(s: &Structure, storey: usize, p: DVec2) -> Option<usize> {
    s.units
        .iter()
        .position(|u| u.storey == storey && u.pieces.iter().any(|q| geom::contains(q, p)))
}

/// The home of `s` a window on `storey` belongs to, from a point `p` just inside it: the unit
/// holding `p` on its storey, else on the nearest storey that has one there (a village house is
/// one unit, on its ground storey). `None` where that unit is no home.
pub fn home_at(s: &Structure, storey: usize, p: DVec2) -> Option<usize> {
    let mut storeys: Vec<usize> = (0..s.storeys.len()).collect();
    storeys.sort_by_key(|&k| k.abs_diff(storey));
    storeys
        .into_iter()
        .find_map(|k| unit_at(s, k, p))
        .filter(|&k| matches!(s.units[k].use_, Use::Home(_)))
}

/// The share of homes whose household hangs lined curtains it can draw across its windows
/// (D-080 step 2). Forge's estimate: French homes commonly hang both a sheer and drapes (*voilage*
/// and *double rideaux*); no survey was found.
pub const CURTAINS: f64 = 0.6;

/// The colour of the curtains of home `unit` of mass `mass` (0 to 7, `glass.slang`'s
/// `CURTAIN_COLOURS`), or `None` where its household hangs none: [`CURTAINS`] of the homes, by
/// a draw of the home's own, the same at every hour.
pub fn curtains(mass: u32, unit: usize) -> Option<u8> {
    let draw = crate::mix(u64::from(mass) << 20 | (unit as u64) << 4 | 0x9);
    (((draw % 1000) as f64) < CURTAINS * 1000.0).then_some(((draw >> 20) % 8) as u8)
}

/// The share of its windows whose curtains a household has drawn after dark (D-080 step 2), by
/// what it is doing, whether the window's room is lit and whether the street sees in at it (a
/// ground floor's window on the street, which has no shutters): fewer in a room in use, most
/// when it goes to bed; an empty home has none drawn. Forge's estimates, after
/// research/home-lighting.md §8.5 (an opaque curtain or blind at a tenth of a street's windows
/// at night, where shutters close most of the others).
pub fn curtains_drawn(state: Evening, lit: bool, street: bool) -> f64 {
    let share: f64 = match (state, lit) {
        (Evening::Empty, _) => return 0.0,
        (Evening::Away, _) => 0.3,
        (Evening::Up, false) => 0.3,
        (Evening::Up, true) => 0.4,
        (Evening::TurningIn, false) => 0.6,
        (Evening::TurningIn, true) => 0.8,
    };
    if street {
        (share + 0.3).min(1.0)
    } else {
        share
    }
}

/// The share of homes whose household keeps sheers at its windows, so that the street cannot
/// see in (D-080 step 2): the faked rooms' (`ROOM_CURTAINS` in `meshlet.slang`, the owner's).
pub const SHEERS: f64 = 0.45;

/// Whether the household of home `unit` of mass `mass` keeps sheers at its windows: a draw of
/// the home's own, [`SHEERS`] of them, the same at every hour.
pub fn sheers(mass: u32, unit: usize) -> bool {
    let draw = crate::mix(u64::from(mass) << 20 | (unit as u64) << 4 | 0x5) % 1000;
    (draw as f64) < SHEERS * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_procgen::city::{example, plan, structure};

    /// D-080 step 2: a house asleep closes more of its shutters than one that is up, and a
    /// room in use fewer than a dark one.
    #[test]
    fn a_sleeping_house_closes_more_shutters_than_one_that_is_up() {
        let share = shutters_closed;
        assert!(share(Evening::Up, true) < share(Evening::Up, false));
        assert!(share(Evening::Up, false) < share(Evening::Away, false));
        assert!(share(Evening::Away, false) < share(Evening::TurningIn, true));
        assert!(share(Evening::TurningIn, false) < share(Evening::Empty, false));
        for state in [
            Evening::Empty,
            Evening::Away,
            Evening::Up,
            Evening::TurningIn,
        ] {
            for lit in [false, true] {
                assert!((0.0..=1.0).contains(&share(state, lit)));
            }
        }
    }

    /// D-080 step 2: nearly half the homes keep sheers, a home the same answer each time, and
    /// a window upstairs in a house of one unit belongs to the home on its ground storey.
    #[test]
    fn nearly_half_the_homes_keep_sheers_at_every_window() {
        const HOMES: u32 = 4000;
        let with = (0..HOMES)
            .filter(|&h| sheers(h / 4, (h % 4) as usize))
            .count();
        let share = with as f64 / f64::from(HOMES);
        assert!((share - SHEERS).abs() < 0.04, "{share}");
        assert_eq!(sheers(7, 1), sheers(7, 1));
        let size = 600.0;
        let city = plan(&example::site(size, 10.0), &example::params(size));
        let masses = forge_procgen::city::mass::masses(
            &city,
            &forge_procgen::city::bible::StyleBible::default(),
            7,
        );
        let structures = structure::structures(&city, &masses);
        let (mut upstairs, mut found) = (0, 0);
        for s in structures.iter().filter(|s| s.storeys.len() > 1) {
            for (k, u) in s.units.iter().enumerate() {
                if !matches!(u.use_, Use::Home(_)) {
                    continue;
                }
                let Some(p) = u
                    .pieces
                    .iter()
                    .map(|q| geom::centroid(q))
                    .zip(&u.pieces)
                    .find(|(p, q)| geom::contains(q, *p))
                    .map(|(p, _)| p)
                else {
                    continue;
                };
                assert_eq!(home_at(s, u.storey, p), Some(k));
                // A storey with no unit of its own there: the nearest one's.
                for storey in (0..s.storeys.len()).filter(|&o| unit_at(s, o, p).is_none()) {
                    upstairs += 1;
                    found += usize::from(home_at(s, storey, p).is_some());
                }
            }
        }
        assert_eq!(found, upstairs, "{found} of {upstairs} upstairs windows");
    }

    /// D-080 step 2: six homes in ten hang curtains, each its colour; they draw more of them to
    /// go to bed than in a room in use, more where the street sees in, none in an empty home.
    #[test]
    fn a_household_draws_its_curtains_to_go_to_bed() {
        const HOMES: u32 = 4000;
        let hung: Vec<u8> = (0..HOMES)
            .filter_map(|h| curtains(h / 4, (h % 4) as usize))
            .collect();
        let share = hung.len() as f64 / f64::from(HOMES);
        assert!((share - CURTAINS).abs() < 0.04, "{share}");
        assert!(hung.iter().all(|&c| c < 8));
        assert!((0..8).all(|c| hung.contains(&c)));
        assert_eq!(curtains(7, 1), curtains(7, 1));
        let drawn = curtains_drawn;
        assert!(drawn(Evening::Up, true, false) < drawn(Evening::TurningIn, true, false));
        assert!(drawn(Evening::Up, true, false) < drawn(Evening::Up, true, true));
        assert_eq!(drawn(Evening::Empty, true, true), 0.0);
        for state in [Evening::Away, Evening::Up, Evening::TurningIn] {
            for lit in [false, true] {
                for street in [false, true] {
                    assert!((0.0..=1.0).contains(&drawn(state, lit, street)));
                }
            }
        }
    }

    /// D-080 step 2: a household up after dark lights one or two rooms, by what it is doing.
    #[test]
    fn a_household_lights_one_or_two_rooms_after_dark() {
        use RoomKind::{Bathroom, Bedroom, Dining, Kitchen, Landing, Living, Study};
        let home = [
            Living, Kitchen, Dining, Bedroom, Bedroom, Bathroom, Study, Landing,
        ];
        let count = |lit: &[bool]| lit.iter().filter(|&&l| l).count();
        let (mut late, mut supper, mut away) = (0, 0, 0);
        const HOMES: u64 = 1000;
        for seed in 0..HOMES {
            // After supper: where it sits, a second room at most, a landing while passing.
            let lit = evening_rooms(Evening::Up, 22.5, &home, seed);
            assert!(lit[0] && count(&lit) <= 3, "{seed}: {lit:?}");
            late += count(&lit);
            // At supper: where it cooks.
            let lit = evening_rooms(Evening::Up, 19.0, &home, seed);
            assert!(lit[1] && count(&lit) <= 4, "{seed}: {lit:?}");
            supper += count(&lit);
            // Turning in: its bedroom, the rooms downstairs dark.
            let lit = evening_rooms(Evening::TurningIn, 23.0, &home, seed);
            assert!(lit[3] && !lit[0] && !lit[1] && !lit[2], "{seed}: {lit:?}");
            away += count(&evening_rooms(Evening::Away, 23.0, &home, seed));
            assert_eq!(count(&evening_rooms(Evening::Empty, 23.0, &home, seed)), 0);
        }
        let mean = |n: usize| n as f64 / HOMES as f64;
        assert!((1.0..1.6).contains(&mean(late)), "late {}", mean(late));
        assert!(
            (1.6..2.6).contains(&mean(supper)),
            "supper {}",
            mean(supper)
        );
        assert!(mean(away) < 0.3, "away {}", mean(away));
        // One room is where it sits, cooks and sleeps.
        assert_eq!(evening_rooms(Evening::Up, 22.0, &[Living], 7), [true]);
        assert_eq!(evening_rooms(Evening::Up, 19.0, &[Living], 7), [true]);
        assert_eq!(
            evening_rooms(Evening::TurningIn, 23.0, &[Living], 7),
            [true]
        );
        // A lit room without reading lamps has its ceiling light on; a bedroom with them its
        // bedside lamps, its ceiling light seldom; a living room one or both, never neither.
        let (mut bedside, mut ceilings, mut both) = (0, 0, 0);
        for seed in 0..HOMES {
            assert_eq!(evening_fittings(Kitchen, false, seed), (true, false));
            let (ceiling, reading) = evening_fittings(Bedroom, true, seed);
            assert!(reading);
            bedside += usize::from(ceiling);
            let (ceiling, reading) = evening_fittings(Living, true, seed);
            assert!(ceiling || reading);
            ceilings += usize::from(ceiling);
            both += usize::from(ceiling && reading);
        }
        assert!((0.1..0.2).contains(&mean(bedside)), "{}", mean(bedside));
        assert!((0.34..0.46).contains(&mean(ceilings)), "{}", mean(ceilings));
        assert!((0.14..0.26).contains(&mean(both)), "{}", mean(both));
    }

    #[test]
    fn the_residents_light_their_flats_in_the_evening_and_sleep_in_the_small_hours() {
        let size = 4000.0;
        let city = plan(&example::site(size, 10.0), &example::params(size));
        let masses = forge_procgen::city::mass::masses(
            &city,
            &forge_procgen::city::bible::StyleBible::default(),
            7,
        );
        let structures = structure::structures(&city, &masses);
        let holds: Vec<Occupancy> = structures.iter().map(units::occupancy).collect();
        let near: Vec<usize> = (0..masses.len()).step_by(7).collect();
        // The share of households at home and awake, and of the homes' windows lit (one window
        // a home, the empty ones dark).
        let at = |hour: f64| {
            let r = Residents::new(
                &city,
                &masses,
                &structures,
                &holds,
                &Mix::adults(),
                hour,
                &near,
            );
            let (all, up) = r.households;
            assert!(all > 500, "{all} households");
            let lit = near
                .iter()
                .flat_map(|&m| {
                    let s = &structures[m];
                    (0..s.units.len())
                        .filter(|&k| matches!(s.units[k].use_, Use::Home(_)))
                        .map(move |k| (s, k))
                })
                .filter_map(|(s, k)| {
                    let spot =
                        (u64::from(s.mass) << 20 ^ k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                    r.lit(s, Some(k), spot)
                })
                .collect::<Vec<bool>>();
            let windows = lit.iter().filter(|&&l| l).count() as f64 / lit.len() as f64;
            (up as f64 / all as f64, windows)
        };
        let (evening, evening_lit) = at(21.0);
        let (noon, _) = at(12.0);
        let (night, night_lit) = at(3.0);
        println!(
            "awake at home: 21:00 {evening:.2}, 12:00 {noon:.2}, 3:00 {night:.2}; homes' windows \
             lit: 21:00 {evening_lit:.2}, 3:00 {night_lit:.2}"
        );
        assert!(evening > 0.7, "21:00 {evening}");
        assert!(noon < evening, "12:00 {noon}");
        assert!(night < 0.1, "3:00 {night}");
        // Between a fifth and a third of the windows lit at 21:00 (15 to 30 % of a street's at
        // the evening's peak, research/home-lighting.md), one in twenty or fewer at 3:00.
        assert!((0.2..0.35).contains(&evening_lit), "21:00 {evening_lit}");
        assert!(night_lit < 0.06, "3:00 {night_lit}");
        // The offices by day, hardly at night.
        assert!(office_lights(10.0) > 0.6 && office_lights(3.0) < 0.06);
        // Each unit is found from a point inside it, as a window finds its own.
        let (mut checked, mut found) = (0, 0);
        for s in &structures {
            for (k, u) in s.units.iter().enumerate() {
                let Some(piece) = u.pieces.iter().max_by(|a, b| {
                    geom::signed_area(a)
                        .abs()
                        .total_cmp(&geom::signed_area(b).abs())
                }) else {
                    continue;
                };
                let p = geom::centroid(piece);
                if !geom::contains(piece, p) {
                    continue;
                }
                checked += 1;
                found += usize::from(unit_at(s, u.storey, p) == Some(k));
            }
        }
        assert!(
            checked > 1000 && found == checked,
            "{found} of {checked} units found"
        );
    }
}
