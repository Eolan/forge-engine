//! Houses thought from their rooms (`research/parcels-and-rooms.md` §4; the owner, 2026-10-16:
//! "a house or structure should be thought by thinking about the rooms, the real space inside
//! and the minimum required to make it a liveable space, depending on how rich it is"). A
//! household's programme, the rooms it needs and how big, comes from its size and its means;
//! the plan lays them on a lot of a given width, storey by storey: a hall with the stair along
//! one party wall the whole depth, the rooms in a column beside it from the front to the back,
//! the day rooms on the ground floor and the bedrooms above. The footprint's depth and the
//! storeys come out of the rooms, not the rooms out of a footprint.

use super::cores::{CORE_WALL, FLIGHT, HOUSE_HALL};

/// How well off a household is: it grows the programme in rooms before it grows them in size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Means {
    /// One or two rooms, the kitchen in the living room, at the minimums.
    Poor,
    /// A living room, a kitchen, a bedroom a couple and one a child or two.
    Modest,
    /// A bedroom a person, a dining room, a study, two bathrooms.
    Comfortable,
    /// Reception rooms, suites with their bathrooms, service rooms.
    Rich,
}

/// What a room is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomKind {
    /// The living room; the kitchen too where there is no other.
    Living,
    /// The kitchen.
    Kitchen,
    /// The dining room.
    Dining,
    /// A bedroom.
    Bedroom,
    /// A bathroom.
    Bathroom,
    /// A study.
    Study,
    /// A reception room.
    Salon,
    /// A service room: a laundry, a pantry, a maid's room.
    Service,
    /// A store room.
    Store,
    /// A landing: the corridor from the hall across the house between its front and back rooms,
    /// each of them opening on to it, on a storey where a bedroom would be entered through
    /// another room ([`plan`]; the owner, 2026-10-29: "two bedroom should not be linked together
    /// except if there is another door to a corridor for each").
    Landing,
}

impl RoomKind {
    /// Whether the room belongs to the day: on the ground floor, before the bedrooms.
    fn by_day(self) -> bool {
        matches!(
            self,
            Self::Living | Self::Kitchen | Self::Dining | Self::Salon | Self::Service | Self::Store
        )
    }
}

/// A room wanted: its kind and its floor area, m².
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// What it is for.
    pub kind: RoomKind,
    /// Its floor area wanted, m².
    pub area: f64,
}

/// France's decency minimum for the main room, m² (decree 2002-120), and for a room let on its
/// own: the floor under every room here.
pub const ROOM_MIN: f64 = 9.0;
/// The floor every bedroom has once the walls stand, m² (the owner, 2026-10-19: "10.5 m²"; every
/// one of them, 2026-12-31): a double bed with a way round it.
pub const BEDROOM: f64 = 10.5;
/// The area a living room keeps where a bedroom beside it needs depth, m²: a modest
/// household's ([`programme`]).
pub const LIVING: f64 = 18.0;
/// The hall's width from the party wall's middle, metres: half the party wall ([`WALL`]) and the
/// house's core (`cores`), its straight flight with handrails (1.1 m) and the corridor beside it a
/// wheelchair passes (1.2 m) between walls of 0.2 m, from the front to the back on every storey.
pub const HALL: f64 = WALL + 2.0 * CORE_WALL + FLIGHT + HOUSE_HALL;
/// Half a party wall, metres (an old stone house's, 0.5 m, `structure`): the plan's width runs
/// between the party walls' middles, so the hall starts and the rooms end this far in.
pub const WALL: f64 = 0.25;
/// A room's depth at least and at most, metres: a room is wider than a corridor and no deeper
/// than daylight reaches from its window.
pub const DEPTH: (f64, f64) = (2.6, 6.5);

/// The rooms a household of `people` needs by its `means`: the day rooms first, then the
/// bedrooms and bathrooms, each with its area (the research's table by means).
pub fn programme(people: u32, means: Means) -> Vec<Room> {
    let people = people.max(1);
    let couples = u32::from(people >= 2);
    let others = people - 2 * couples;
    let room = |kind, area: f64| Room { kind, area };
    let mut rooms = Vec::new();
    match means {
        Means::Poor => {
            // The kitchen in the living room; one bedroom a couple, one for every two others.
            rooms.push(room(RoomKind::Living, 12.0));
            for _ in 0..(couples + others.div_ceil(2)).max(1) {
                rooms.push(room(RoomKind::Bedroom, ROOM_MIN));
            }
            rooms.push(room(RoomKind::Bathroom, 3.0));
        }
        Means::Modest => {
            rooms.push(room(RoomKind::Living, LIVING));
            rooms.push(room(RoomKind::Kitchen, 8.0));
            for _ in 0..couples {
                rooms.push(room(RoomKind::Bedroom, 13.0));
            }
            for _ in 0..others.div_ceil(2) {
                rooms.push(room(RoomKind::Bedroom, 10.0));
            }
            rooms.push(room(RoomKind::Bathroom, 4.0));
        }
        Means::Comfortable => {
            rooms.push(room(RoomKind::Living, 30.0));
            rooms.push(room(RoomKind::Kitchen, 12.0));
            rooms.push(room(RoomKind::Dining, 14.0));
            rooms.push(room(RoomKind::Study, 10.0));
            for _ in 0..couples {
                rooms.push(room(RoomKind::Bedroom, 16.0));
            }
            for _ in 0..others {
                rooms.push(room(RoomKind::Bedroom, 12.0));
            }
            rooms.push(room(RoomKind::Bathroom, 5.0));
            rooms.push(room(RoomKind::Bathroom, 5.0));
        }
        Means::Rich => {
            rooms.push(room(RoomKind::Salon, 50.0));
            rooms.push(room(RoomKind::Dining, 25.0));
            rooms.push(room(RoomKind::Kitchen, 18.0));
            rooms.push(room(RoomKind::Study, 15.0));
            rooms.push(room(RoomKind::Service, 10.0));
            rooms.push(room(RoomKind::Store, 8.0));
            // A suite a couple and a suite a person: a bedroom with its bathroom.
            for _ in 0..(couples + others) {
                rooms.push(room(RoomKind::Bedroom, 20.0));
                rooms.push(room(RoomKind::Bathroom, 8.0));
            }
            rooms.push(room(RoomKind::Service, 10.0));
        }
    }
    rooms
}

/// A room laid out: its kind, its storey, and its rectangle on the lot, metres from the lot's
/// street-side left corner, `x` along the street and `y` into the depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// What it is for.
    pub kind: RoomKind,
    /// Its storey, 0 the ground floor.
    pub storey: usize,
    /// Its extent along the street, metres from the lot's left corner (the hall takes the first
    /// [`HALL`]).
    pub x: (f64, f64),
    /// Its extent into the depth, metres from the street.
    pub y: (f64, f64),
    /// The floor area it asked, m² (the programme's).
    pub area: f64,
}

/// A house's plan: its width along the street, the depth its rooms took, and its rooms by
/// storey. The hall and the stair run from `x = 0` to [`HALL`] the whole depth on every storey.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Its width along the street, metres.
    pub width: f64,
    /// The depth its rooms took, metres.
    pub depth: f64,
    /// Its rooms by storey, each storey's in bands from the front to the back, side by side
    /// across each band.
    pub storeys: Vec<Vec<Placed>>,
}

impl Plan {
    /// The plan made `depth` deep where it is shallower: every storey's last band stretched to
    /// it, its rooms the larger (a house deep enough for its straight flight, [`super::houses`]);
    /// where a storey's last band is its landing, the band before it, the landing moved back. A
    /// storey with a landing, or where a bedroom is still entered through another room, is laid
    /// round a landing again at the new depth where it fits ([`plan`]: a row deepens its houses
    /// after their plans; stretched, a storey of one band before its landing got rooms 7 m deep
    /// lit from the street alone).
    pub fn deepen(&mut self, depth: f64) {
        if depth <= self.depth {
            return;
        }
        let end = self.width - WALL;
        for st in &mut self.storeys {
            stretch(st, self.depth, depth);
            let rooms: Vec<Placed> = st
                .iter()
                .filter(|r| r.kind != RoomKind::Landing)
                .copied()
                .collect();
            if (rooms.len() < st.len() || bedroom_through(st))
                && let Some((laid, _)) = with_landing(&rooms, end, depth, depth)
            {
                *st = laid;
            }
        }
        self.depth = depth;
    }

    /// This plan laid otherwise so that storey `k`'s bedrooms may have their floor ([`BEDROOM`]),
    /// where its bands cannot give it ([`super::interior`] shares a storey's depth between them
    /// first), the least change first (the owner, 2026-12-31, told it "would mean larger or fewer
    /// rooms": "do every bedroom"): a bedroom trades places with a study of another storey; a
    /// bathroom of the storey goes to another storey, as it is, then with that storey's kitchen
    /// opened into its living room; the storey does without its smallest bedroom, or its two
    /// smallest, where the house keeps another (round its landing, or without one,
    /// [`without_landing`]); last, the bathroom goes where the rooms give up
    /// some of what they asked for it. Its depth, its width and its count of storeys
    /// stay.
    pub fn roomier(&self, k: usize) -> Vec<Plan> {
        let single = |st: &[Placed]| bands(st).len() == st.len();
        let (mut out, mut tight) = (Vec::new(), Vec::new());
        let Some(here) = self.storeys.get(k) else {
            return out;
        };
        let with = |changed: &[(usize, Vec<Placed>)]| {
            let mut plan = self.clone();
            for (j, st) in changed {
                plan.storeys[*j].clone_from(st);
            }
            plan
        };
        let laid = |mut st: Vec<Placed>| {
            relayout(&mut st, self.depth);
            arrange(&mut st);
            st
        };
        let of = |st: &[Placed], kind: RoomKind| st.iter().position(|r| r.kind == kind);
        let others: Vec<usize> = (0..self.storeys.len()).filter(|&j| j != k).collect();
        if let Some(b) = of(here, RoomKind::Bedroom) {
            for &j in &others {
                if let Some(s) = of(&self.storeys[j], RoomKind::Study) {
                    let (mut st, mut there) = (here.clone(), self.storeys[j].clone());
                    (st[b].kind, there[s].kind) = (RoomKind::Study, RoomKind::Bedroom);
                    (st[b].area, there[s].area) = (there[s].area, st[b].area);
                    out.push(with(&[(k, st), (j, there)]));
                }
            }
        }
        if let Some(b) = of(here, RoomKind::Bathroom).filter(|_| single(here) && here.len() > 1) {
            let mut st = here.clone();
            let bath = st.remove(b);
            let st = laid(st);
            for open in [false, true] {
                for &j in &others {
                    let there = &self.storeys[j];
                    if !single(there) || of(there, RoomKind::Bathroom).is_some() {
                        continue;
                    }
                    let there = if open {
                        // The living room gives up what a bathroom as deep as a plan's least
                        // takes, and keeps [`LIVING`].
                        open_kitchen(there)
                            .filter(|st| st.len() == 1)
                            .and_then(|mut st| {
                                let most = (self.depth - DEPTH.0) * (st[0].x.1 - st[0].x.0);
                                st[0].area = st[0].area.min(most);
                                (st[0].area >= LIVING).then_some(st)
                            })
                    } else {
                        Some(there.clone())
                    };
                    let Some(mut there) = there else {
                        continue;
                    };
                    there.push(Placed {
                        storey: j,
                        y: (self.depth, self.depth + DEPTH.0),
                        ..bath
                    });
                    // Where a room there would not keep what it asked, the last resort.
                    let needed: f64 = bands(&there).iter().map(|b| least(&there, b.0)).sum();
                    if needed <= self.depth + 1e-6 {
                        out.push(with(&[(k, st.clone()), (j, laid(there))]));
                    } else {
                        tight.push(with(&[(k, st.clone()), (j, laid(there))]));
                    }
                }
            }
        }
        // The storey without its smallest bedroom, then without its two smallest, round its
        // landing again where it has one.
        let bedrooms = |st: &[Placed]| st.iter().filter(|r| r.kind == RoomKind::Bedroom).count();
        let mut left = self.storeys.iter().map(|st| bedrooms(st)).sum::<usize>();
        let mut st: Vec<Placed> = here
            .iter()
            .filter(|r| r.kind != RoomKind::Landing)
            .copied()
            .collect();
        for _ in 0..2 {
            let least = (0..st.len())
                .filter(|&i| st[i].kind == RoomKind::Bedroom)
                .min_by(|&i, &j| st[i].area.total_cmp(&st[j].area));
            let Some(i) = least.filter(|_| left > 1 && st.len() > 1) else {
                break;
            };
            st.remove(i);
            left -= 1;
            if single(here) {
                out.push(with(&[(k, laid(st.clone()))]));
                continue;
            }
            if let Some(two) = without_landing(&st, self.width - WALL) {
                out.push(with(&[(k, laid(two))]));
            }
            if let Some((round, _)) = with_landing(&st, self.width - WALL, self.depth, self.depth) {
                out.push(with(&[(k, round)]));
            }
        }
        out.extend(tight);
        out
    }

    /// The rooms' floor area over all the storeys, m² (the hall and the landings left out).
    pub fn rooms_area(&self) -> f64 {
        self.storeys
            .iter()
            .flatten()
            .filter(|r| r.kind != RoomKind::Landing)
            .map(|r| (r.x.1 - r.x.0) * (r.y.1 - r.y.0))
            .sum()
    }
}

/// A storey's rooms `placed`, `old` deep, made `depth` deep: its last band stretched, or where
/// its last band is its landing the band before it, the landing moved back.
fn stretch(placed: &mut [Placed], old: f64, depth: f64) {
    let landing = placed
        .iter()
        .find(|r| r.kind == RoomKind::Landing && (r.y.1 - old).abs() < 1e-9)
        .map(|r| r.y.0);
    for r in placed.iter_mut() {
        match landing {
            Some(l0) if r.kind == RoomKind::Landing => r.y = (l0 + depth - old, depth),
            Some(l0) if (r.y.1 - l0).abs() < 1e-9 => r.y.1 = l0 + depth - old,
            Some(_) => {}
            None if (r.y.1 - old).abs() < 1e-9 => r.y.1 = depth,
            None => {}
        }
    }
}

/// The rooms of `programme` laid on a lot `width` wide (at least [`HALL`] plus a room's least
/// width) and at most `max_depth` deep: beside the hall, in bands from the front to the back,
/// each band as deep as its first room is square (within [`DEPTH`]) and its rooms side by side
/// across the width left, the largest first and the small ones filling the bands' ends; when a
/// storey is full the next begins, the day rooms first on the ground floor, the bedrooms and
/// bathrooms above. A band's rooms share its width and every storey's last band stretches to
/// the house's depth, so the bands tile each storey and the storeys stack. A room's area may
/// grow for it, never shrink under what was asked (but a room wider than the house, which
/// takes the whole width at the deepest a room goes, and the rooms round a landing, which keep
/// [`ROOM_MIN`] where the storey is too shallow for what they asked: [`with_landing`]).
pub fn plan(programme: &[Room], width: f64, max_depth: f64) -> Plan {
    // The rooms end at the far party wall's half.
    let end = width - WALL;
    let inner = (end - HALL).max(2.4);
    let mut rooms: Vec<Room> = programme.to_vec();
    // The day rooms first, the largest first; the night rooms in the programme's order, each
    // bathroom after the bedrooms it serves (a suite's beside its bedroom): sorted by area, the
    // bathrooms all came last and a storey of them went on top.
    rooms.sort_by(|a, b| {
        b.kind
            .by_day()
            .cmp(&a.kind.by_day())
            .then(if a.kind.by_day() {
                b.area.total_cmp(&a.area)
            } else {
                std::cmp::Ordering::Equal
            })
    });
    // The bedrooms go upstairs together once the day rooms take half the ground floor's depth; a
    // small household keeps to one floor. The first of them decides: a bathroom alone went up
    // after a bedroom stayed down, a floor for 3 m².
    let mut night = false;
    let upstairs = |r: &Room, storeys: usize, y: f64, night: bool| {
        !r.kind.by_day() && !night && storeys == 1 && y >= max_depth * 0.5
    };
    let mut storeys: Vec<Vec<Placed>> = vec![Vec::new()];
    // A band's depth from its first room's area: as deep as the room is square, or as its area
    // across the width left asks, within [`DEPTH`] and the plan's depth.
    let band = |area: f64| {
        let d = area.sqrt().clamp(DEPTH.0, DEPTH.1);
        let d = if area / d > inner {
            (area / inner).clamp(DEPTH.0, DEPTH.1)
        } else {
            d
        };
        d.min(max_depth)
    };
    let mut y = 0.0;
    let mut i = 0;
    // Every pass places a band or moves one room (at most once a storey): far fewer than this.
    let mut passes = 0usize;
    while i < rooms.len() {
        passes += 1;
        assert!(
            passes <= 64 * (programme.len() + 2),
            "rooms::plan does not end: {} rooms, {} storeys",
            rooms.len(),
            storeys.len()
        );
        let first = rooms[i];
        let d = band(first.area);
        let up = upstairs(&first, storeys.len(), y, night);
        // Only small rooms left past the storey's depth (a bathroom, a store): the storey's bands
        // give up the depth they spare for them rather than a floor holding a bathroom alone, its
        // street front blank (the owner, 2026-10-16).
        let small = rooms[i..]
            .iter()
            .all(|r| matches!(r.kind, RoomKind::Bathroom | RoomKind::Store));
        let k = storeys.len() - 1;
        if y > 0.0
            && !up
            && small
            && y + d > max_depth + 1e-9
            && squeeze(&mut storeys[k], y + d - max_depth)
        {
            y = max_depth - d;
        }
        if y > 0.0 && (y + d > max_depth + 1e-9 || up) {
            arrange(storeys.last_mut().expect("a storey"));
            storeys.push(Vec::new());
            y = 0.0;
            // Its band's depth, as the band will take it.
            let company = band(ROOM_MIN);
            if small && company + d <= max_depth + 1e-9 {
                // Still a storey for them alone: a room with a window keeps them company at the
                // front (the owner, 2026-10-16: "it can be an office, a guest room, or an utility
                // room (although they tend to be downstairs)"), an office where the household has
                // none, else a guest room. Only where both fit the depth, so the next band places
                // the bathroom: on a shallow lot it never fitted behind the office, and an office
                // went in again and again until the memory ran out (Windows down twice, 2026-10-16).
                let kind = if rooms.iter().any(|r| r.kind == RoomKind::Study) {
                    RoomKind::Bedroom
                } else {
                    RoomKind::Study
                };
                rooms.insert(
                    i,
                    Room {
                        kind,
                        area: ROOM_MIN,
                    },
                );
                continue;
            }
            // A storey's front band holds a room with a window, not a store or a bathroom: the
            // next room that is comes first.
            if let Some(j) = rooms[i..]
                .iter()
                .position(|r| !matches!(r.kind, RoomKind::Bathroom | RoomKind::Store))
                .filter(|&j| j > 0)
            {
                let r = rooms.remove(i + j);
                rooms.insert(i, r);
                continue;
            }
        }
        let storey = storeys.len() - 1;
        let start = storeys[storey].len();
        let mut x = HALL;
        while i < rooms.len() {
            let r = rooms[i];
            let w = (r.area / d).max(2.4);
            if x > HALL && (x + w > end + 1e-9 || upstairs(&r, storeys.len(), y, night)) {
                break;
            }
            let w = w.min(end - x);
            storeys[storey].push(Placed {
                kind: r.kind,
                storey,
                x: (x, x + w),
                y: (y, y + d),
                area: r.area,
            });
            night |= !r.kind.by_day();
            x += w;
            i += 1;
        }
        // The band's rooms share what is left of its width, in proportion.
        let used = x - HALL;
        if used < inner - 1e-9 {
            let scale = inner / used;
            let mut at = HALL;
            for r in &mut storeys[storey][start..] {
                let w = (r.x.1 - r.x.0) * scale;
                r.x = (at, at + w);
                at += w;
            }
        }
        if let Some(last) = storeys[storey].last_mut() {
            last.x.1 = end;
        }
        y += d;
    }
    arrange(storeys.last_mut().expect("a storey"));
    let depth = storeys
        .iter()
        .filter_map(|s| s.last().map(|r| r.y.1))
        .fold(0.0, f64::max);
    for s in &mut storeys {
        if let Some(end) = s.last().map(|r| r.y.1) {
            for r in s.iter_mut().filter(|r| (r.y.1 - end).abs() < 1e-9) {
                r.y.1 = depth;
            }
        }
    }
    rebalance(&mut storeys, depth);
    // The storeys where a bedroom would be entered through another room round a landing, the
    // plan made as deep as the deepest of them needs within `max_depth`, the other storeys'
    // last bands stretched to it; a storey whose rooms fit round none stays as it was.
    let mut target = storeys
        .iter()
        .filter(|st| bedroom_through(st))
        .filter_map(|st| with_landing(st, end, depth, max_depth).map(|(_, d)| d))
        .fold(depth, f64::max);
    for st in &mut storeys {
        let laid = if bedroom_through(st) {
            with_landing(st, end, target, target)
        } else {
            None
        };
        match laid {
            Some((laid, _)) => *st = laid,
            // Left alone where the plan keeps its depth: snapped to it, a band's end an ulp off
            // would move.
            None if target > depth => stretch(st, depth, target),
            None => {}
        }
    }
    // A storey whose rooms fit round no landing (a study, four bedrooms and two bathrooms across
    // 7.3 m) sends its study to another storey's front or back band where it fits beside the
    // rooms there, else opens its kitchen into its dining room or its living room, which keeps
    // the kitchen's area and counter (`furnish`; not where the dining room stands on another
    // storey, which takes the counter: a house of one storey, a living room, a kitchen, three
    // bedrooms and a bathroom across 6.9 m), and is laid round a landing with one room fewer,
    // the plan deepened for it within `max_depth`.
    for k in 0..storeys.len() {
        if !bedroom_through(&storeys[k]) {
            continue;
        }
        // The storey laid with the depth it takes, and the storey that took the study.
        let mut done: Option<(Vec<Placed>, f64)> = None;
        let mut moved: Option<(usize, Vec<Placed>)> = None;
        if let Some(s) = storeys[k].iter().position(|r| r.kind == RoomKind::Study) {
            let mut here = storeys[k].clone();
            let study = here.remove(s);
            if let Some(laid) = with_landing(&here, end, target, max_depth)
                && let Some(there) = (0..storeys.len())
                    .filter(|&j| j != k)
                    .find_map(|j| beside(&storeys[j], study, end).map(|t| (j, t)))
            {
                done = Some(laid);
                moved = Some(there);
            }
        }
        let dining_elsewhere = storeys
            .iter()
            .enumerate()
            .any(|(j, o)| j != k && o.iter().any(|r| r.kind == RoomKind::Dining));
        if done.is_none()
            && !dining_elsewhere
            && let Some(at) = storeys[k].iter().position(|r| r.kind == RoomKind::Kitchen)
        {
            let mut open = storeys[k].clone();
            let kitchen = open.remove(at);
            if let Some(into) = [RoomKind::Dining, RoomKind::Living]
                .into_iter()
                .find_map(|kind| open.iter().position(|r| r.kind == kind))
            {
                open[into].area += kitchen.area;
                done = with_landing(&open, end, target, max_depth);
            }
        }
        let Some((laid, d)) = done else {
            continue;
        };
        if let Some((j, there)) = moved {
            storeys[j] = there;
        }
        if d > target {
            for (j, st) in storeys.iter_mut().enumerate() {
                if j != k {
                    stretch(st, target, d);
                }
            }
            target = d;
        }
        storeys[k] = laid;
    }
    Plan {
        width,
        depth: target,
        storeys,
    }
}

/// The storey `placed` with `room` added to its front or back band, from the hall to `end`, the
/// band's rooms each [`NARROW`] wide and the rest of the width shared by their areas, where each
/// keeps its area or [`ROOM_MIN`] in the band's depth; the front band tried first, never a storey
/// with a landing, and only a band of day rooms (a living room, a dining room, a kitchen, a
/// salon), which `room` is entered through: never a bedroom or a bathroom. Its rooms keep their
/// order, `room` last.
fn beside(placed: &[Placed], room: Placed, end: f64) -> Option<Vec<Placed>> {
    let storey = placed.first()?.storey;
    let (x0, x1) = (HALL, end);
    if placed.iter().any(|r| r.kind == RoomKind::Landing) {
        return None;
    }
    let ends = bands(placed);
    let (first, last) = (ends.first()?, ends.last()?);
    [first, last].into_iter().find_map(|&(y0, y1, _)| {
        let mut band: Vec<Placed> = placed
            .iter()
            .filter(|r| (r.y.0 - y0).abs() < 1e-9)
            .copied()
            .collect();
        let day = |r: &Placed| {
            matches!(
                r.kind,
                RoomKind::Living | RoomKind::Dining | RoomKind::Kitchen | RoomKind::Salon
            )
        };
        if !band.iter().all(day) {
            return None;
        }
        band.sort_by(|a, b| a.x.0.total_cmp(&b.x.0));
        band.push(Placed {
            storey,
            y: (y0, y1),
            ..room
        });
        let spare = (x1 - x0) - NARROW * band.len() as f64;
        let total: f64 = band.iter().map(|r| r.area).sum();
        if spare < -1e-9 {
            return None;
        }
        let (mut x, n) = (x0, band.len());
        for (i, r) in band.iter_mut().enumerate() {
            let end = if i + 1 == n {
                x1
            } else {
                x + NARROW + spare * r.area / total
            };
            r.x = (x, end);
            x = end;
        }
        if band
            .iter()
            .any(|r| (r.x.1 - r.x.0) * (y1 - y0) + 1e-6 < r.area.min(ROOM_MIN))
        {
            return None;
        }
        let mut out: Vec<Placed> = placed
            .iter()
            .filter(|r| (r.y.0 - y0).abs() >= 1e-9)
            .copied()
            .collect();
        out.extend(band);
        out.sort_by(|a, b| a.y.0.total_cmp(&b.y.0).then(a.x.0.total_cmp(&b.x.0)));
        Some(out)
    })
}

/// A storey's rooms `placed`, one bedroom and two others at most, in two bands with no landing
/// between them, from the hall to `end`: the bedroom alone at the back, on to the hall, the
/// others at the front, the lit ones by the hall and a bathroom past them. A house of one storey
/// 6.5 m deep gave its landing a fifth of its floor, and its bedroom, 2.06 m deep, held no bed
/// (#488). `None` with more rooms, no bedroom or two, or where the front's do not fit across.
fn without_landing(placed: &[Placed], end: f64) -> Option<Vec<Placed>> {
    let (back, mut front): (Vec<Placed>, Vec<Placed>) =
        placed.iter().partition(|r| r.kind == RoomKind::Bedroom);
    if back.len() != 1 || front.is_empty() || front.len() > 2 {
        return None;
    }
    front.sort_by_key(|r| dark(r.kind));
    let spare = (end - HALL) - NARROW * front.len() as f64;
    if spare < 0.0 {
        return None;
    }
    let total: f64 = front.iter().map(|r| r.area).sum();
    let mut x = HALL;
    // The bands told apart by their start until `relayout` lays them over the depth.
    for r in &mut front {
        let w = NARROW + spare * r.area / total.max(1e-6);
        (r.x, r.y) = ((x, x + w), (0.0, 1.0));
        x += w;
    }
    front.push(Placed {
        x: (HALL, end),
        y: (1.0, 2.0),
        ..back[0]
    });
    Some(front)
}

/// A band's rooms laid across it ([`with_landing`]), each with its start and end along the front.
type Band = Vec<(Placed, f64, f64)>;

/// A landing's depth, metres: a corridor a wheelchair passes along (1.20 m; the owner's rule,
/// 2026-10-14: wheelchair first).
pub const LANDING: f64 = 1.2;

/// Whether a bedroom of the storey `placed` would be entered through another room: the hall opens
/// on to each band's first room alone (`interior`), the others through it.
pub fn bedroom_through(placed: &[Placed]) -> bool {
    !placed.iter().any(|r| r.kind == RoomKind::Landing)
        && placed
            .iter()
            .any(|r| r.kind == RoomKind::Bedroom && r.x.0 > HALL + 1e-6)
}

/// The storey `placed` laid round a landing [`LANDING`] deep from the hall across the house
/// (the owner, 2026-10-29: "Having to have to go through a bedroom to reach the second one is
/// very unusual"): its rooms in a band before the landing and one behind it, against the front
/// and the back walls (the first room at the front, the others shared between them every way that
/// fits across, a room that wants a window on either side first, then the shallower), the dark
/// ones at the bands' starts by the hall, each room [`NARROW`] wide ([`NARROW_DARK`] a dark one) and
/// the rest of the width shared by their areas, the bands as deep as their rooms need and the
/// depth left shared by that. Where no two bands and the landing fit `depth`, the rooms ask
/// [`ROOM_MIN`] at most; on a storey too shallow for two bands, one band before the landing.
/// Every room then opens on to the landing. The first of these that fits `depth`, else the one
/// that deepens the storey least within `max_depth`, with the depth it takes; `None` where none
/// fits.
fn with_landing(
    placed: &[Placed],
    end: f64,
    depth: f64,
    max_depth: f64,
) -> Option<(Vec<Placed>, f64)> {
    let storey = placed.first()?.storey;
    // From the hall to the far party wall's half: the rooms given may not reach them (a study
    // gone from a band's start or end).
    let (x0, x1) = (HALL, end);
    let lit: Vec<Placed> = placed.iter().filter(|r| !dark(r.kind)).copied().collect();
    let unlit: Vec<Placed> = placed.iter().filter(|r| dark(r.kind)).copied().collect();
    let (first, rest) = lit.split_first()?;
    let rest: Vec<Placed> = rest.iter().chain(&unlit).copied().collect();
    // Every way of sharing the rooms after the first between the front and the back (a storey
    // holds a dozen rooms at most: 2^11 ways), the one sharing their areas evenly first.
    if rest.len() > 11 {
        return None;
    }
    let mut even = 0usize;
    let (mut front_area, mut back_area) = (first.area, 0.0);
    for (i, r) in rest.iter().enumerate() {
        if back_area <= front_area {
            even |= 1 << i;
            back_area += r.area;
        } else {
            front_area += r.area;
        }
    }
    let split = |mask: usize| {
        let mut front = vec![*first];
        let mut back = Vec::new();
        for (i, r) in rest.iter().enumerate() {
            if mask & (1 << i) != 0 {
                back.push(*r);
            } else {
                front.push(*r);
            }
        }
        (front, back)
    };
    // A band's rooms across the width, the dark ones first, by the hall: each [`NARROW`] wide, a
    // dark one [`NARROW_DARK`], and the rest shared by their areas; `None` where they do not fit
    // across. The far end is a corner house's street side, whose windows a bathroom there took
    // from a bedroom beside it (800 m, a house whose back is a party wall).
    let least = |r: &Placed| if dark(r.kind) { NARROW_DARK } else { NARROW };
    let across = |band: &[Placed]| -> Option<Band> {
        let mut band = band.to_vec();
        band.sort_by_key(|r| !dark(r.kind));
        let total: f64 = band.iter().map(|r| r.area).sum();
        let spare = (x1 - x0) - band.iter().map(least).sum::<f64>();
        if spare < -1e-9 {
            return None;
        }
        let mut x = x0;
        Some(
            band.iter()
                .enumerate()
                .map(|(i, r)| {
                    let end = if i + 1 == band.len() {
                        x1
                    } else {
                        x + least(r) + spare * r.area / total.max(1e-9)
                    };
                    let out = (*r, x, end);
                    x = end;
                    out
                })
                .collect(),
        )
    };
    // How deep a band must be for its rooms to keep their areas, at most `most` each.
    let need = |band: &[(Placed, f64, f64)], most: f64| {
        band.iter()
            .map(|(r, a, b)| r.area.min(most) / (b - a).max(1e-6))
            .fold(DEPTH.0, f64::max)
    };
    // The bands from the front with their rooms, the landing among them (`None`): the depth they
    // need, their rooms asking `most` at most.
    type Bands = [Option<Band>];
    let needs = |bands: &Bands, most: f64| -> Vec<f64> {
        bands
            .iter()
            .map(|b| b.as_ref().map_or(LANDING, |b| need(b, most)))
            .collect()
    };
    // Laid `depth` deep: the landing [`LANDING`], the bands sharing the rest by what they need.
    let lay = |bands: &Bands, most: f64, depth: f64| -> Vec<Placed> {
        let needs = needs(bands, most);
        let rooms: f64 = needs
            .iter()
            .zip(bands)
            .filter(|(_, b)| b.is_some())
            .map(|(n, _)| n)
            .sum();
        let left = depth - LANDING * bands.iter().filter(|b| b.is_none()).count() as f64;
        let mut out = Vec::new();
        let mut y = 0.0;
        for (i, (band, n)) in bands.iter().zip(&needs).enumerate() {
            let end = if i + 1 == bands.len() {
                depth
            } else {
                y + band.as_ref().map_or(LANDING, |_| n * left / rooms)
            };
            match band {
                Some(rs) => out.extend(rs.iter().map(|&(r, a, b)| Placed {
                    storey,
                    x: (a, b),
                    y: (y, end),
                    ..r
                })),
                None => out.push(Placed {
                    kind: RoomKind::Landing,
                    storey,
                    x: (x0, x1),
                    y: (y, end),
                    area: 0.0,
                }),
            }
            y = end;
        }
        out
    };
    let deep = |(b, most): (&Bands, f64)| needs(b, most).iter().sum::<f64>();
    // The two bands' layouts that fit across: those with a room that wants a window on either
    // side of the landing first, then the shallower (the even split first among equals).
    let mut layouts: Vec<Vec<Option<Band>>> = Vec::new();
    let masks = std::iter::once(even).chain((0..1usize << rest.len()).filter(|&m| m != even));
    for mask in masks {
        let (front, back) = split(mask);
        if back.is_empty() {
            continue;
        }
        if let (Some(f), Some(b)) = (across(&front), across(&back)) {
            layouts.push(vec![Some(f), None, Some(b)]);
        }
    }
    let lit_both = |b: &Bands| {
        b.iter()
            .flatten()
            .all(|band| band.iter().any(|(r, _, _)| !dark(r.kind)))
    };
    // Stable: among equals the earlier, the even split first.
    layouts.sort_by(|a, b| {
        lit_both(b)
            .cmp(&lit_both(a))
            .then(deep((a.as_slice(), f64::MAX)).total_cmp(&deep((b.as_slice(), f64::MAX))))
    });
    let mut all = lit.clone();
    all.extend(&unlit);
    let one: Vec<Vec<Option<Band>>> = across(&all)
        .map(|one| vec![vec![Some(one), None]])
        .unwrap_or_default();
    // In order of preference, each with the room it asks: the two bands keeping the areas asked,
    // then keeping them at [`ROOM_MIN`] at most (rooms lit front and back before a storey lit
    // from the street alone), then the one band the same.
    let options: Vec<(&Bands, f64)> = [&layouts, &one]
        .into_iter()
        .flat_map(|ls| {
            [f64::MAX, ROOM_MIN]
                .into_iter()
                .flat_map(move |most| ls.iter().map(move |b| (b.as_slice(), most)))
        })
        .collect();
    let &(bands, most) = options
        .iter()
        .find(|&&o| deep(o) <= depth + 1e-9)
        .or_else(|| {
            options
                .iter()
                .filter(|&&o| deep(o) <= max_depth + 1e-9)
                .min_by(|&&a, &&b| deep(a).total_cmp(&deep(b)))
        })?;
    let depth = depth.max(deep((bands, most)));
    Some((lay(bands, most, depth), depth))
}

/// A storey's bands (`placed`) in their order from the front: a band with a room that wants a
/// window first and another last, against the street and the back walls, the bands of bathrooms,
/// stores and service rooms between them, where a row house's middle has no outside wall
/// (`research/house-layouts.md` rule 14: a bedroom in the middle band had no window). The rooms
/// then in that order, front to back.
fn arrange(placed: &mut [Placed]) {
    let bands = bands(placed);
    let lit: Vec<usize> = (0..bands.len()).filter(|&b| bands[b].2).collect();
    let mut order: Vec<usize> = Vec::with_capacity(bands.len());
    order.extend(lit.first());
    order.extend((0..bands.len()).filter(|&b| !bands[b].2));
    if lit.len() > 2 {
        order.extend(&lit[1..lit.len() - 1]);
    }
    if lit.len() > 1 {
        order.extend(lit.last());
    }
    let mut at = 0.0;
    let moved: Vec<(f64, f64, f64)> = order
        .iter()
        .map(|&b| {
            let (y0, y1, _) = bands[b];
            at += y1 - y0;
            (y0, at - (y1 - y0), at)
        })
        .collect();
    for r in placed.iter_mut() {
        if let Some(&(_, s, e)) = moved.iter().find(|m| (m.0 - r.y.0).abs() < 1e-9) {
            r.y = (s, e);
        }
    }
    placed.sort_by(|a, b| a.y.0.total_cmp(&b.y.0).then(a.x.0.total_cmp(&b.x.0)));
}

/// How many of a storey's bands (`placed`) hold a room that wants a window: more than two, and one of
/// them stands in the middle, lit only from a side wall if at all (#308).
pub fn lit_bands(placed: &[Placed]) -> usize {
    bands(placed).iter().filter(|b| b.2).count()
}

/// Whether a room does without a window: a bathroom, a store, a service room, a landing.
pub(crate) fn dark(kind: RoomKind) -> bool {
    matches!(
        kind,
        RoomKind::Bathroom | RoomKind::Store | RoomKind::Service | RoomKind::Landing
    )
}

/// A storey's bands from the front: each one's start, end, and whether a room of it wants a
/// window.
fn bands(placed: &[Placed]) -> Vec<(f64, f64, bool)> {
    let mut bands: Vec<(f64, f64, bool)> = Vec::new();
    for r in placed {
        match bands.iter_mut().find(|b| (b.0 - r.y.0).abs() < 1e-9) {
            Some(b) => b.2 |= !dark(r.kind),
            None => bands.push((r.y.0, r.y.1, !dark(r.kind))),
        }
    }
    bands.sort_by(|a, b| a.0.total_cmp(&b.0));
    bands
}

/// The depth the band of `placed` starting at `y0` needs for each of its rooms to keep the area
/// it asked, and at least [`DEPTH`]'s least.
fn least(placed: &[Placed], y0: f64) -> f64 {
    placed
        .iter()
        .filter(|r| (r.y.0 - y0).abs() < 1e-9)
        .map(|r| r.area / (r.x.1 - r.x.0).max(1e-6))
        .fold(DEPTH.0, f64::max)
}

/// A storey's bands laid again over `depth` in their order: each as deep as it needs
/// ([`least`]), and the rest shared in proportion to that; where they do not all fit, each its
/// present depth, in proportion.
fn relayout(placed: &mut [Placed], depth: f64) {
    let bands = bands(placed);
    let leasts: Vec<f64> = bands.iter().map(|b| least(placed, b.0)).collect();
    let needed: f64 = leasts.iter().sum();
    let sizes: Vec<f64> = if needed <= depth + 1e-9 {
        leasts.iter().map(|l| l * depth / needed).collect()
    } else {
        let now: f64 = bands.iter().map(|b| b.1 - b.0).sum();
        bands.iter().map(|b| (b.1 - b.0) * depth / now).collect()
    };
    // Each band's old start, new start and new end.
    let mut at = 0.0;
    let moved: Vec<(f64, f64, f64)> = bands
        .iter()
        .zip(&sizes)
        .enumerate()
        .map(|(i, (b, size))| {
            let start = at;
            at = if i + 1 == bands.len() {
                depth
            } else {
                at + size
            };
            (b.0, start, at)
        })
        .collect();
    for r in placed.iter_mut() {
        if let Some(&(_, s, e)) = moved.iter().find(|m| (m.0 - r.y.0).abs() < 1e-9) {
            r.y = (s, e);
        }
    }
}

/// A row house's rooms that want a window out of a storey's middle, where it has no outside wall
/// (2026-10-17: the village's 20 unlit rooms, most of them a storey of three bedrooms one behind
/// the other under a storey of an office and a bathroom 8.8 m deep). A middle band of bedrooms
/// or a study moves to the nearest storey above, else below but never to the ground floor, whose
/// front or back is free of such a room and whose depth lets every room keep what it asked; both
/// storeys' bands then share their depth by what they need ([`relayout`]) and are arranged again.
/// A bedroom that finds no such storey comes down to the ground floor's back where opening the
/// kitchen into the living room ([`open_kitchen`]) frees it; a study becomes a utility room
/// (`Service`); else it stays.
fn rebalance(storeys: &mut [Vec<Placed>], depth: f64) {
    let n = storeys.len();
    let same = |r: &Placed, y0: f64| (r.y.0 - y0).abs() < 1e-9;
    // A kitchen upstairs over a dining room comes down into it, a kitchen-diner on the ground
    // floor (five comfortable houses of the village cooked on their first floor, the dining room
    // a storey below), where its band was its own and the ground floor's depth keeps every
    // room at what it asked.
    if let Some(d) = storeys
        .first()
        .and_then(|g| g.iter().position(|r| r.kind == RoomKind::Dining))
        && let Some((s, k)) = (1..n).find_map(|s| {
            storeys[s]
                .iter()
                .position(|r| r.kind == RoomKind::Kitchen)
                .map(|k| (s, k))
        })
    {
        let kitchen = storeys[s][k];
        let alone = storeys[s].iter().filter(|r| same(r, kitchen.y.0)).count() == 1;
        let mut ground = storeys[0].clone();
        ground[d].area += kitchen.area;
        let fits = bands(&ground)
            .iter()
            .map(|b| least(&ground, b.0))
            .sum::<f64>()
            <= depth + 1e-9;
        if alone && fits {
            storeys[0] = ground;
            storeys[s].remove(k);
            for t in [0, s] {
                relayout(&mut storeys[t], depth);
                arrange(&mut storeys[t]);
            }
        }
    }
    // The middle bands that stay, by storey and start.
    let mut stay: Vec<(usize, f64)> = Vec::new();
    // Each pass moves, turns or keeps a band: far fewer passes than this.
    let rooms: usize = storeys.iter().map(Vec::len).sum();
    for _ in 0..4 * rooms + 1 {
        let found = (0..n).find_map(|k| {
            let b = bands(&storeys[k]);
            (1..b.len().saturating_sub(1))
                .find(|&i| b[i].2 && !stay.iter().any(|s| s.0 == k && (s.1 - b[i].0).abs() < 1e-9))
                .map(|i| (k, b[i].0))
        });
        let Some((k, y0)) = found else {
            return;
        };
        let band: Vec<Placed> = storeys[k].iter().filter(|r| same(r, y0)).copied().collect();
        // Only the night's rooms move: a kitchen upstairs is no answer.
        let night =
            |r: &Placed| dark(r.kind) || matches!(r.kind, RoomKind::Bedroom | RoomKind::Study);
        if !band.iter().all(night) {
            give_up(&mut storeys[k], depth, &mut stay, k, y0);
            continue;
        }
        let need = least(&band, y0);
        let free = |s: &[Placed]| {
            let b = bands(s);
            b.iter().filter(|b| b.2).count() < 2
                && b.iter().map(|b| least(s, b.0)).sum::<f64>() + need <= depth + 1e-9
        };
        let mut target = (k + 1..n).chain((1..k).rev()).find(|&j| free(&storeys[j]));
        // Else a bedroom comes down to the ground floor's back, the kitchen opening into the
        // living room to make way: a bedroom on the level, near the garden.
        if target.is_none()
            && k > 0
            && band.iter().any(|r| r.kind == RoomKind::Bedroom)
            && let Some(ground) = open_kitchen(&storeys[0]).filter(|g| free(g))
        {
            storeys[0] = ground;
            target = Some(0);
        }
        if let Some(j) = target {
            storeys[k].retain(|r| !same(r, y0));
            // Behind storey j's bands, then laid with them.
            storeys[j].extend(band.iter().map(|r| Placed {
                storey: j,
                y: (depth, depth + r.y.1 - r.y.0),
                ..*r
            }));
            for s in [j, k] {
                relayout(&mut storeys[s], depth);
                arrange(&mut storeys[s]);
            }
        } else if band
            .iter()
            .all(|r| dark(r.kind) || r.kind == RoomKind::Study)
        {
            for r in storeys[k].iter_mut().filter(|r| same(r, y0)) {
                if r.kind == RoomKind::Study {
                    r.kind = RoomKind::Service;
                }
            }
            arrange(&mut storeys[k]);
        } else if let Some((s, study)) = band
            .iter()
            .all(|r| r.kind == RoomKind::Bedroom || dark(r.kind))
            .then(|| {
                // A study on an outside wall gives its place to the bedroom and becomes a utility
                // room in the middle: a bedroom needs the window more.
                (0..n).filter(|&s| s != k).find_map(|s| {
                    let b = bands(&storeys[s]);
                    let ends = [b.first(), b.last()];
                    storeys[s]
                        .iter()
                        .position(|r| {
                            r.kind == RoomKind::Study
                                && storeys[s].iter().filter(|o| same(o, r.y.0)).count() == 1
                                && ends.iter().flatten().any(|e| (e.0 - r.y.0).abs() < 1e-9)
                        })
                        .map(|i| (s, i))
                })
            })
            .flatten()
        {
            // The two storeys as they would be, kept only where both keep their rooms' areas.
            let mut there: Vec<Placed> = storeys[s].clone();
            let moved = there.remove(study);
            there.extend(band.iter().map(|r| Placed {
                storey: s,
                y: (depth, depth + r.y.1 - r.y.0),
                ..*r
            }));
            let mut here: Vec<Placed> = storeys[k]
                .iter()
                .copied()
                .filter(|r| !same(r, y0))
                .collect();
            here.push(Placed {
                kind: RoomKind::Service,
                storey: k,
                y: (depth, depth + moved.y.1 - moved.y.0),
                ..moved
            });
            let fit =
                |p: &[Placed]| bands(p).iter().map(|b| least(p, b.0)).sum::<f64>() <= depth + 1e-9;
            if fit(&there) && fit(&here) {
                storeys[s] = there;
                storeys[k] = here;
                for t in [s, k] {
                    relayout(&mut storeys[t], depth);
                    arrange(&mut storeys[t]);
                }
            } else {
                give_up(&mut storeys[k], depth, &mut stay, k, y0);
            }
        } else {
            give_up(&mut storeys[k], depth, &mut stay, k, y0);
        }
    }
}

/// Where no other storey takes a middle band's rooms (`rebalance`): storey `k`'s rooms laid again
/// in two bands of rooms that want a window, front and back, and one of the dark ones between
/// ([`repack`]); else the band at `y0` stays.
fn give_up(placed: &mut Vec<Placed>, depth: f64, stay: &mut Vec<(usize, f64)>, k: usize, y0: f64) {
    match repack(placed, depth) {
        Some(packed) => {
            *placed = packed;
            arrange(placed);
        }
        None => stay.push((k, y0)),
    }
}

/// A room's width at least across its band, metres (the plan's, `plan`).
const NARROW: f64 = 2.4;
/// A bathroom's, a store's or a service room's width at least beside a landing, metres: a bath's
/// length (1.70 m) across it ([`with_landing`]).
const NARROW_DARK: f64 = 1.7;

/// A storey's rooms laid again in at most three bands (#308): those that want a window in two,
/// against the front and the back (the first of them at the front, then each to the lighter
/// side), the dark ones in one between, each band's rooms [`NARROW`] wide and the rest of the width
/// shared by their areas, the bands as deep as their rooms need ([`relayout`]). A row house whose sides are its
/// neighbours' has windows at its front and its back alone, and a storey of an office before two
/// bedrooms before a bedroom with its bathroom (the 700 m village's) left the middle pair dark.
/// `None` where a band's rooms do not fit across at [`NARROW`] each or the bands are deeper than
/// `depth`.
fn repack(placed: &[Placed], depth: f64) -> Option<Vec<Placed>> {
    let x0 = placed.iter().map(|r| r.x.0).fold(f64::MAX, f64::min);
    let x1 = placed.iter().map(|r| r.x.1).fold(f64::MIN, f64::max);
    let lit: Vec<&Placed> = placed.iter().filter(|r| !dark(r.kind)).collect();
    let unlit: Vec<&Placed> = placed.iter().filter(|r| dark(r.kind)).collect();
    let (first, rest) = lit.split_first()?;
    let (mut front, mut back) = (vec![*first], Vec::new());
    let (mut front_area, mut back_area) = (first.area, 0.0);
    for r in rest {
        if back_area <= front_area {
            back.push(*r);
            back_area += r.area;
        } else {
            front.push(*r);
            front_area += r.area;
        }
    }
    let mut out = Vec::with_capacity(placed.len());
    for (b, band) in [front, unlit, back]
        .iter()
        .filter(|b| !b.is_empty())
        .enumerate()
    {
        // Each room [`NARROW`] wide, and the rest of the width shared by area.
        let total: f64 = band.iter().map(|r| r.area).sum();
        let spare = (x1 - x0) - NARROW * band.len() as f64;
        if spare < -1e-9 {
            return None;
        }
        let mut x = x0;
        for (i, r) in band.iter().enumerate() {
            let end = if i + 1 == band.len() {
                x1
            } else {
                x + NARROW + spare * r.area / total
            };
            // The bands told apart by their start until `relayout` lays them over the depth.
            out.push(Placed {
                x: (x, end),
                y: (b as f64, b as f64 + 1.0),
                ..**r
            });
            x = end;
        }
    }
    let need: f64 = bands(&out).iter().map(|b| least(&out, b.0)).sum();
    if need > depth + 1e-9 {
        return None;
    }
    relayout(&mut out, depth);
    Some(out)
}

/// The storey `placed` with its kitchen opened into its living room, the kitchen's area the
/// living room's (a living room keeps the kitchen's counter where the house has no kitchen,
/// `furnish`), its band given up: when the kitchen has a band of its own and there is a living
/// room.
fn open_kitchen(placed: &[Placed]) -> Option<Vec<Placed>> {
    let kitchen = *placed.iter().find(|r| r.kind == RoomKind::Kitchen)?;
    let alone = placed
        .iter()
        .filter(|r| (r.y.0 - kitchen.y.0).abs() < 1e-9)
        .count()
        == 1;
    let mut out: Vec<Placed> = placed
        .iter()
        .filter(|r| r.kind != RoomKind::Kitchen)
        .copied()
        .collect();
    let living = out.iter_mut().find(|r| r.kind == RoomKind::Living)?;
    living.area += kitchen.area;
    alone.then_some(out)
}

/// A storey's bands (`placed`) made `by` metres shallower in all, each giving up depth in
/// proportion to what it spares: none under [`DEPTH`]'s least, none of its rooms under what it
/// asked or [`ROOM_MIN`], whichever is less. Whether they could.
fn squeeze(placed: &mut [Placed], by: f64) -> bool {
    // The bands' starts, in order, and what each spares.
    let mut bands: Vec<(f64, f64, f64)> = Vec::new();
    for r in placed.iter() {
        let least = (r.area.min(ROOM_MIN) / (r.x.1 - r.x.0).max(1e-6)).max(DEPTH.0);
        match bands.iter_mut().find(|b| (b.0 - r.y.0).abs() < 1e-9) {
            Some(b) => b.2 = b.2.max(least),
            None => bands.push((r.y.0, r.y.1, least)),
        }
    }
    let spare: f64 = bands.iter().map(|b| (b.1 - b.0 - b.2).max(0.0)).sum();
    if spare < by - 1e-9 || bands.is_empty() {
        return false;
    }
    // Each band's new start and end, from the front.
    let mut at = 0.0;
    let new: Vec<(f64, f64, f64)> = bands
        .iter()
        .map(|b| {
            let give = (b.1 - b.0 - b.2).max(0.0) / spare * by;
            let start = at;
            at += b.1 - b.0 - give;
            (b.0, start, at)
        })
        .collect();
    for r in placed.iter_mut() {
        if let Some(&(_, s, e)) = new.iter().find(|n| (n.0 - r.y.0).abs() < 1e-9) {
            r.y = (s, e);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The programme as `plan` laid it: a kitchen opened into the dining room (`rebalance`'s
    /// kitchen-diner) or the living room (`open_kitchen`) is that room's area.
    fn as_laid(plan: &Plan, programme: &[Room]) -> Vec<Room> {
        let kitchens = plan
            .storeys
            .iter()
            .flatten()
            .filter(|r| r.kind == RoomKind::Kitchen)
            .count();
        let mut out = programme.to_vec();
        if kitchens == 0
            && let Some(k) = out.iter().position(|r| r.kind == RoomKind::Kitchen)
        {
            let kitchen = out.remove(k);
            let into = if out.iter().any(|r| r.kind == RoomKind::Dining) {
                RoomKind::Dining
            } else {
                RoomKind::Living
            };
            if let Some(room) = out.iter_mut().find(|r| r.kind == into) {
                room.area += kitchen.area;
            }
        }
        out
    }

    /// Every room of `programme` placed, an office or a guest room more at most beside a
    /// storey's bathroom.
    fn every_room_placed(plan: &Plan, programme: &[Room]) {
        let programme = as_laid(plan, programme);
        let placed = plan
            .storeys
            .iter()
            .flatten()
            .filter(|r| r.kind != RoomKind::Landing)
            .count();
        assert!(
            placed >= programme.len() && placed <= programme.len() + plan.storeys.len(),
            "every room placed: {placed} of {}",
            programme.len()
        );
    }

    fn check(plan: &Plan, programme: &[Room], max_depth: f64) {
        assert!(plan.depth <= max_depth + 1e-9, "depth {}", plan.depth);
        every_room_placed(plan, programme);
        let programme = &as_laid(plan, programme)[..];
        // Each storey's rooms tile it beside the hall, none over another.
        for (k, storey) in plan.storeys.iter().enumerate() {
            let mut area = 0.0;
            for (a, r) in storey.iter().enumerate() {
                assert_eq!(r.storey, k);
                assert!(
                    r.x.0 >= HALL - 1e-9
                        && r.x.1 <= plan.width - WALL + 1e-9
                        && r.y.0 >= -1e-9
                        && r.y.1 <= plan.depth + 1e-9,
                    "a room off the house: {r:?}"
                );
                area += (r.x.1 - r.x.0) * (r.y.1 - r.y.0);
                for o in &storey[..a] {
                    let apart = r.x.1 <= o.x.0 + 1e-9
                        || o.x.1 <= r.x.0 + 1e-9
                        || r.y.1 <= o.y.0 + 1e-9
                        || o.y.1 <= r.y.0 + 1e-9;
                    assert!(apart, "rooms over each other: {r:?} {o:?}");
                }
            }
            let floor = (plan.width - WALL - HALL) * plan.depth;
            assert!(
                (area - floor).abs() < 1e-6,
                "storey {k} tiled: {area:.2} of {floor:.2} m²"
            );
        }
        // No room under the minimum, none under what it asked.
        let mut asked: Vec<f64> = programme.iter().map(|r| r.area).collect();
        asked.sort_by(f64::total_cmp);
        let mut got: Vec<f64> = plan
            .storeys
            .iter()
            .flatten()
            .filter(|r| r.kind != RoomKind::Landing)
            .map(|r| (r.x.1 - r.x.0) * (r.y.1 - r.y.0))
            .collect();
        got.sort_by(f64::total_cmp);
        for (a, g) in asked.iter().zip(&got) {
            assert!(
                g + 1e-6 >= a.min(ROOM_MIN) || *a < ROOM_MIN,
                "{g:.1} m² for {a:.1}"
            );
        }
    }

    #[test]
    fn a_modest_family_of_four_fits_a_village_lot_on_two_storeys() {
        let p = programme(4, Means::Modest);
        assert_eq!(
            p.iter().filter(|r| r.kind == RoomKind::Bedroom).count(),
            2,
            "a couple's bedroom and the children's"
        );
        let plan = plan(&p, 6.2, 12.0);
        check(&plan, &p, 12.0);
        assert!(
            (2..=3).contains(&plan.storeys.len()),
            "{} storeys",
            plan.storeys.len()
        );
        assert!(plan.storeys[0].iter().all(|r| r.kind.by_day()));
        assert!(plan.rooms_area() >= 50.0, "{:.0} m²", plan.rooms_area());
    }

    /// No storey holds only bathrooms or stores (the owner, 2026-10-16: a floor for a bathroom
    /// left its street front blank).
    #[test]
    fn no_storey_is_a_bathroom_alone() {
        let mut alone = Vec::new();
        for means in [Means::Poor, Means::Modest, Means::Comfortable, Means::Rich] {
            for people in 1..=6 {
                for width in [5.8, 6.2, 7.0, 8.5, 10.0, 12.0] {
                    for max_depth in [8.0, 10.0, 12.0] {
                        let p = programme(people, means);
                        let plan = plan(&p, width, max_depth);
                        check(&plan, &p, max_depth);
                        let lone = plan.storeys.iter().any(|s| {
                            s.iter()
                                .all(|r| matches!(r.kind, RoomKind::Bathroom | RoomKind::Store))
                        });
                        if lone {
                            alone.push(format!("{means:?} {people} on {width} × {max_depth}"));
                        }
                    }
                }
            }
        }
        assert!(alone.is_empty(), "{} {alone:?}", alone.len());
    }

    /// Every plan ends with every room placed, on lots as shallow as a room (the houses' lots
    /// cap the depth): an office added for a bathroom that never fitted behind it looped until
    /// the memory ran out (2026-10-16).
    #[test]
    fn every_plan_ends_on_shallow_lots() {
        for means in [Means::Poor, Means::Modest, Means::Comfortable, Means::Rich] {
            for people in 1..=6 {
                for width in [5.8, 6.2, 8.5, 12.0] {
                    for max_depth in [2.6, 3.0, 4.0, 5.0, 5.5, 6.0, 7.0] {
                        let p = programme(people, means);
                        let plan = plan(&p, width, max_depth);
                        every_room_placed(&plan, &p);
                        assert!(plan.depth <= max_depth + 1e-9);
                    }
                }
            }
        }
    }

    /// A row house one room wide and 12 m deep (the village's core, lots of 6.2 m and more): a storey of three
    /// bedrooms one behind the other kept its middle one dark under a storey of an office and a
    /// bathroom 8.8 m deep. The village's poor and modest households in houses of two storeys or
    /// more keep every bedroom and study on an outside wall now, and every plan still tiles and
    /// keeps its rooms' areas.
    #[test]
    fn a_row_house_keeps_its_bedrooms_on_its_outside_walls() {
        for means in [Means::Poor, Means::Modest] {
            for people in 1..=6 {
                for width in [6.2, 6.5, 7.2] {
                    let p = programme(people, means);
                    let plan = plan(&p, width, 12.0);
                    check(&plan, &p, 12.0);
                    // A house of one storey has nowhere else to put it.
                    if plan.storeys.len() == 1 {
                        continue;
                    }
                    for (k, s) in plan.storeys.iter().enumerate() {
                        let b = bands(s);
                        for (i, band) in b.iter().enumerate().take(b.len() - 1).skip(1) {
                            let night = s.iter().any(|r| {
                                (r.y.0 - band.0).abs() < 1e-9
                                    && matches!(r.kind, RoomKind::Bedroom | RoomKind::Study)
                            });
                            assert!(
                                !night,
                                "{means:?}, {people} people, {width} m: storey {k}'s band {i} in \
                                 the middle: {:?}",
                                plan.storeys
                            );
                        }
                    }
                }
            }
        }
    }

    /// A comfortable household in a row house of two storeys, 9 to 12 m wide and 12 m deep (the 700 m
    /// village's house 52, #308): its upper storey of an office, two bathrooms and three bedrooms took
    /// three bands of rooms that want a window, and two bedrooms stood in the middle, dark. Packed
    /// again ([`repack`]), they keep to the front and the back, and every plan still tiles and keeps
    /// its rooms' areas.
    #[test]
    fn a_wide_row_house_keeps_its_bedrooms_on_its_outside_walls() {
        for people in 2..=5 {
            for width in [9.0, 10.0, 10.85, 12.0] {
                let p = programme(people, Means::Comfortable);
                let plan = plan(&p, width, 12.0);
                check(&plan, &p, 12.0);
                if plan.storeys.len() == 1 {
                    continue;
                }
                for (k, s) in plan.storeys.iter().enumerate() {
                    assert!(
                        lit_bands(s) <= 2,
                        "{people} people, {width} m: storey {k} has {} lit bands: {:?}",
                        lit_bands(s),
                        plan.storeys
                    );
                }
            }
        }
    }

    /// No plan enters a bedroom through another room: on a storey where one would be, the rooms
    /// stand round a landing from the hall, each opening on to it (the owner, 2026-10-29: "two
    /// bedroom should not be linked together except if there is another door to a corridor for
    /// each"), every household on lots 5.8 to 16 m wide and 6 to 12 m deep in the houses of three
    /// storeys at most that the villages build, and every plan still tiles and keeps its rooms'
    /// areas (or the minimum).
    #[test]
    fn no_bedroom_is_entered_through_another_room() {
        let mut through = Vec::new();
        for means in [Means::Poor, Means::Modest, Means::Comfortable, Means::Rich] {
            for people in 1..=6 {
                for width in [5.8, 6.2, 7.0, 8.5, 9.0, 10.0, 10.85, 12.0, 14.0, 16.0] {
                    for max_depth in [6.0, 7.0, 8.3, 9.0, 10.0, 12.0] {
                        let p = programme(people, means);
                        let plan = plan(&p, width, max_depth);
                        check(&plan, &p, max_depth);
                        // No house takes more than three storeys (`houses`): its lot stays a
                        // garden.
                        let built = plan.storeys.len() <= 3;
                        for (k, s) in plan.storeys.iter().enumerate() {
                            if built && bedroom_through(s) {
                                through.push(format!(
                                    "{means:?} {people} on {width} × {max_depth}, storey {k}"
                                ));
                            }
                            // A landing's rooms all reach it.
                            if let Some(l) = s.iter().find(|r| r.kind == RoomKind::Landing) {
                                for r in s.iter().filter(|r| r.kind != RoomKind::Landing) {
                                    let on = (r.y.1 - l.y.0).abs() < 1e-9
                                        || (r.y.0 - l.y.1).abs() < 1e-9;
                                    assert!(on, "a room off the landing: {r:?} {s:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(through.is_empty(), "{} {through:#?}", through.len());
    }

    #[test]
    fn a_poor_household_keeps_the_minimums() {
        let p = programme(3, Means::Poor);
        let plan = plan(&p, 6.2, 10.0);
        check(&plan, &p, 10.0);
        for r in plan.storeys.iter().flatten() {
            let area = (r.x.1 - r.x.0) * (r.y.1 - r.y.0);
            if matches!(r.kind, RoomKind::Living | RoomKind::Bedroom) {
                assert!(area >= ROOM_MIN - 1e-9, "{area:.1} m² {:?}", r.kind);
            }
        }
    }

    #[test]
    fn a_rich_house_takes_a_wide_lot_and_its_suites_go_upstairs() {
        let p = programme(5, Means::Rich);
        let plan = plan(&p, 14.0, 16.0);
        check(&plan, &p, 16.0);
        assert!(plan.storeys.len() >= 2);
        assert!(plan.rooms_area() >= 250.0, "{:.0} m²", plan.rooms_area());
        let upstairs = plan.storeys[1..].iter().flatten();
        assert!(upstairs.clone().any(|r| r.kind == RoomKind::Bedroom));
    }
}
