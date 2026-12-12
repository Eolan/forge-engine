//! Grown plants meshed for the renderer (D-063, #296; city-plan's forest until then): a plant's
//! branch graph ([`forge_flora::grow`]) as wood, crown lumps and leaf cards ([`grown_mesh`]), and
//! the opaque proxy the probes' rays meet in the cards' stead ([`grown_proxy`], #297). Sections:
//! 0 the bark, 1 the crown's cores, 2 the leaf cards (cut from the leaf atlas,
//! `forge_render::textures::leaves`), 3 the proxy's crown, 4 the crown's shells on its ladder
//! ([`grown_shells`], D-075). [`grow_plant`] grows and meshes one.

use forge_flora::Conditions;
use forge_flora::graph::{NO_PARENT, TreeGraph};
use forge_flora::species::{Foliage, Habit, LeafSpray, SHOOT_VARIANTS, Species};
use glam::Vec3;

use crate::procedural::TriMesh;

/// A grown plant's meshes: the drawn one ([`grown_mesh`]), the probes' proxy ([`grown_proxy`])
/// and the next step on its ladder ([`grown_shells`]), with its height and its crown's width, metres.
pub struct GrownPlant {
    /// The plant as drawn: sections 0 to 2.
    pub mesh: TriMesh,
    /// What the probes' rays meet in its stead: sections 0 and 3.
    pub proxy: TriMesh,
    /// The plant at the middle of its ladder (D-075's L1, [`grown_shells`]): sections 0 and 4.
    pub shells: TriMesh,
    /// What the shadow rays from far points meet in its stead ([`grown_shadow_proxy`]): sections
    /// 0 and 3.
    pub shadow: TriMesh,
    /// Its wood alone (section 0), which the far shadow rays meet beside its crown's volume of
    /// leaves (D-114); empty for a shrub, whose stems are not drawn.
    pub wood: TriMesh,
    /// Its crown's lumps, each a centre and a radius ([`crown_lumps`]): the spheres of its
    /// crown's volume of leaves (D-114).
    pub lumps: Vec<(Vec3, f32)>,
    /// Its crown's shells' mean diameter, metres: where they stand in for the cards, a lump
    /// should be a few pixels across (the ladder's crossing, D-075).
    pub lump: f32,
    /// Its height, at least 10 cm.
    pub height: f32,
    /// Its crown's width, at least 10 cm.
    pub crown: f32,
}

/// Species `s` grown in `conditions` and meshed (`forge_flora::grow::individual` gives a forest's
/// individuals): its habit and foliage set the lumps' grid, its look the cards' spray, the
/// conditions' pruning the lifted crown.
pub fn grow_plant(s: &Species, conditions: &Conditions) -> GrownPlant {
    grow_plant_with(s, conditions, Leaves::Lumps)
}

/// How a grown plant's leaves are drawn ([`grow_plant_with`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Leaves {
    /// Leaf cards round its crown's lumps ([`grown_mesh`]).
    #[default]
    Lumps,
    /// Shoots at its twig tips, hung from its twigs ([`shoot_mesh`]).
    Shoots,
}

/// [`grow_plant`] with its leaves drawn as `leaves` asks. Its shells and its shadow proxy are its
/// lumps' either way; the proxy the probes' rays meet is smaller for a crown of shoots
/// ([`shoot_proxy`], D-115).
pub fn grow_plant_with(s: &Species, conditions: &Conditions, leaves: Leaves) -> GrownPlant {
    let shrub = s.habit == Habit::Shrub;
    let broad = s.foliage == Foliage::Broad;
    let graph = forge_flora::grow(s, conditions);
    let lift = conditions.pruning.lift as f32;
    let lumps = crown_lumps(&graph, shrub, broad, lift);
    let lump =
        2.0 * CROWN_SHELL * lumps.iter().map(|l| l.1).sum::<f32>() / lumps.len().max(1) as f32;
    GrownPlant {
        mesh: match leaves {
            Leaves::Lumps => grown_mesh(&graph, shrub, broad, lift, s.look.spray),
            Leaves::Shoots => shoot_mesh(&graph, s),
        },
        proxy: match leaves {
            Leaves::Lumps => grown_proxy(&graph, shrub, broad, lift),
            Leaves::Shoots => shoot_proxy(&graph, shrub, broad, lift),
        },
        shells: grown_shells(&graph, shrub, broad, lift),
        shadow: grown_shadow_proxy(&graph, shrub, broad, lift),
        wood: grown_wood(&graph, shrub),
        lump: lump.max(0.05),
        lumps,
        height: graph.height().max(0.1),
        crown: graph.crown_width().max(0.1),
    }
}

/// A grown plant's mesh (`forge_flora`, D-063), a tree's few thousand triangles and a shrub's a
/// few hundred, the full graph's being 2 000 to 250 000: a tree's wood 5 cm thick or more as
/// tapered limbs (section 0; a shrub's twigs hide in its leaves), its leaf clusters gathered
/// on a grid of a sixth of its crown's width (an eighth of a broad-leaved tree's, a third of a
/// shrub's) or a tenth of its height, whichever is larger (a cypress's narrow column took 50 000
/// triangles), each cell's into one lump at their middle: a core of 20 triangles (section 1) in
/// leaf cards cut from `spray` (section 2, [`leaf_cards`]). The cells are keyed in order, so a
/// plant's mesh is the same from run to run.
pub fn grown_mesh(g: &TreeGraph, shrub: bool, broad: bool, lift: f32, spray: LeafSpray) -> TriMesh {
    let mut mesh = TriMesh::default();
    if !shrub {
        wood(&mut mesh, g, WOOD_RADIUS);
    }
    let lumps = crown_lumps(g, shrub, broad, lift);
    let faces = icosahedron();
    // The crown's middle, which the cards' normals bend away from with their lump's.
    let middle = lumps.iter().fold(Vec3::ZERO, |s, l| s + l.0) / lumps.len().max(1) as f32;
    for (i, &(centre, radius)) in lumps.iter().enumerate() {
        // A core of a fifth of the lump, the shade the cards hide and the far crown keeps
        // (it simplifies as a closed mesh; the cards cannot), then the cards round it.
        lump_of(&mut mesh, centre, radius * CROWN_CORE, i as u32 % 8, &faces);
        leaf_cards(&mut mesh, centre, radius, middle, spray, shrub, i as u32);
    }
    let missing = mesh.positions.len() - mesh.uvs.len();
    mesh.uvs.extend(std::iter::repeat_n([0.0, 0.0], missing));
    mesh
}

/// [`grown_mesh`]'s plant as the probes' rays see it (#297): its wood, and each lump of its
/// crown a closed shell of [`CROWN_PROXY`] of the lump's radius in the cards' stead (section 3,
/// the leaves' colour, opaque). A probe ray crossing a crown tested each leaf card it met against
/// the leaf atlas (a candidate each), and the probes' light is too soft to show a leaf.
pub fn grown_proxy(g: &TreeGraph, shrub: bool, broad: bool, lift: f32) -> TriMesh {
    proxy_of(g, shrub, broad, lift, CROWN_PROXY)
}

/// A plant whose leaves are shoots ([`shoot_mesh`]) as the probes' rays see it (D-115 step 1):
/// its wood, and each lump of its crown a closed shell of [`SHOOT_CROWN_PROXY`] of the lump's
/// radius, as [`grown_proxy`]'s but smaller. A crown of shoots is open where a crown of lumps is
/// closed, and the lumps' proxies left its leaves an eighth too dark.
pub fn shoot_proxy(g: &TreeGraph, shrub: bool, broad: bool, lift: f32) -> TriMesh {
    proxy_of(g, shrub, broad, lift, SHOOT_CROWN_PROXY)
}

/// [`grown_mesh`]'s plant as the shadow rays from far points see it (D-075 step 3): its wood, and
/// each lump of its crown a closed shell of [`CROWN_SHADOW`] of the lump's radius (section 3,
/// opaque), whose shadow stands for the cards' without a candidate to test.
pub fn grown_shadow_proxy(g: &TreeGraph, shrub: bool, broad: bool, lift: f32) -> TriMesh {
    proxy_of(g, shrub, broad, lift, CROWN_SHADOW)
}

/// [`grown_mesh`]'s plant's wood alone (D-114): what the far shadow rays meet of it beside its
/// crown's volume of leaves. Empty for a shrub.
pub fn grown_wood(g: &TreeGraph, shrub: bool) -> TriMesh {
    let mut mesh = TriMesh::default();
    if !shrub {
        wood(&mut mesh, g, WOOD_RADIUS);
    }
    mesh.uvs.resize(mesh.positions.len(), [0.0, 0.0]);
    mesh
}

/// A crown's lumps gathered into at most `most` spheres, for its volume of leaves (D-114): a
/// sphere for about every dozen lumps, each round the lumps nearest it (k-means from the lumps
/// farthest apart, weighted by their volumes; the same lumps give the same spheres), its radius
/// its lumps' spread about it and their mean radius. A crown has a hundred lumps and more, which
/// overlap: as spheres of their own, a ray through a wood met hundreds of them, each a candidate
/// for its loop (the sun's shadow pass 1.6 → 5.6 ms on the approach to the village's wood). A far
/// shadow shows no lump.
pub fn crown_spheres(lumps: &[(Vec3, f32)], most: usize) -> Vec<(Vec3, f32)> {
    if lumps.is_empty() || most == 0 {
        return Vec::new();
    }
    let count = lumps.len().div_ceil(12).clamp(1, most);
    // The first centre the first lump's, each next the lump farthest from those chosen.
    let mut centres = vec![lumps[0].0];
    while centres.len() < count {
        let far = lumps
            .iter()
            .map(|l| {
                centres
                    .iter()
                    .map(|c| c.distance_squared(l.0))
                    .fold(f32::MAX, f32::min)
            })
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(i, _)| i);
        centres.push(lumps[far].0);
    }
    let nearest = |centres: &[Vec3], p: Vec3| {
        centres
            .iter()
            .map(|c| c.distance_squared(p))
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(i, _)| i)
    };
    for _ in 0..8 {
        let mut sums = vec![(Vec3::ZERO, 0.0_f32); centres.len()];
        for &(p, r) in lumps {
            let weight = r * r * r;
            let k = nearest(&centres, p);
            sums[k].0 += p * weight;
            sums[k].1 += weight;
        }
        for (centre, (sum, weight)) in centres.iter_mut().zip(sums) {
            if weight > 0.0 {
                *centre = sum / weight;
            }
        }
    }
    // Each sphere's lumps: their spread about its centre, and their mean radius.
    let mut spread = vec![(0.0_f32, 0.0_f32, 0_u32); centres.len()];
    for &(p, r) in lumps {
        let k = nearest(&centres, p);
        spread[k].0 += centres[k].distance_squared(p);
        spread[k].1 += r;
        spread[k].2 += 1;
    }
    centres
        .into_iter()
        .zip(spread)
        .filter(|(_, s)| s.2 > 0)
        .map(|(centre, (squares, radii, n))| {
            let n = n as f32;
            (centre, (squares / n).sqrt() + radii / n)
        })
        .collect()
}

/// The share of a leaf's area that faces a ray, leaves at random angles (the turbid medium's G,
/// Monsi and Saeki 1953): the optical depth of a canopy of leaf area index L is G L.
pub const LEAF_FACING: f32 = 0.5;

/// What a metre of chord through a crown's spheres ([`crown_spheres`]) takes, as an optical depth
/// (D-114): the extinction that gives a plant of leaf area index `leaf_area` (`Look::leaf_area`:
/// square metres of leaf over each square metre under its crown, of width `crown`) an optical
/// depth of [`LEAF_FACING`] times that index straight down, on average over its footprint. The
/// chords of a vertical line through the spheres add up, over the footprint, to the spheres'
/// volume; where spheres overlap their leaves count twice, as their chords do. 0 without spheres.
pub fn crown_extinction(spheres: &[(Vec3, f32)], leaf_area: f32, crown: f32) -> f32 {
    let volume: f32 = spheres
        .iter()
        .map(|l| 4.0 / 3.0 * std::f32::consts::PI * l.1.powi(3))
        .sum();
    if volume <= 0.0 {
        return 0.0;
    }
    let footprint = std::f32::consts::FRAC_PI_4 * crown * crown;
    LEAF_FACING * leaf_area.max(0.0) * footprint / volume
}

/// A crown's far shadow proxy's lump ([`grown_shadow_proxy`]) as a share of the lump's radius:
/// the cards' shadow is as wide as their lumps but full of holes (#302's plan; the probes' three
/// fifths would shrink the far shadows at the switch).
pub const CROWN_SHADOW: f32 = 0.8;

/// The plant's wood and each lump of its crown a closed shell of `share` of its radius,
/// section 3.
fn proxy_of(g: &TreeGraph, shrub: bool, broad: bool, lift: f32, share: f32) -> TriMesh {
    let mut mesh = TriMesh::default();
    if !shrub {
        wood(&mut mesh, g, WOOD_RADIUS);
    }
    let faces = icosahedron();
    for (i, &(centre, radius)) in crown_lumps(g, shrub, broad, lift).iter().enumerate() {
        let first = mesh.sections.len();
        lump_of(&mut mesh, centre, radius * share, i as u32 % 8, &faces);
        mesh.sections[first..].fill(3);
    }
    let missing = mesh.positions.len() - mesh.uvs.len();
    mesh.uvs.extend(std::iter::repeat_n([0.0, 0.0], missing));
    mesh
}

/// [`grown_mesh`]'s plant at the middle of D-075's ladder (L1, #302): its wood, and each lump of
/// its crown a closed shell of [`CROWN_SHELL`] of the lump's radius, a bumped icosahedron of 20
/// triangles (section 4, a row of its own: a lump is a few pixels where it stands in for the
/// cards, [`GrownPlant::lump`]), fewer than the cards and their core:
/// closed, the cluster LOD simplifies it, as it cannot simplify the cards. Its normals bend as
/// the cards' do. Not #297's proxy for the probes, which keeps to three fifths of the lumps and
/// would shrink the crown in sight.
pub fn grown_shells(g: &TreeGraph, shrub: bool, broad: bool, lift: f32) -> TriMesh {
    let mut mesh = TriMesh::default();
    if !shrub {
        wood(&mut mesh, g, WOOD_RADIUS);
    }
    let faces = icosahedron();
    let lumps = crown_lumps(g, shrub, broad, lift);
    // The crown's middle, as the cards' ([`grown_mesh`]).
    let middle = lumps.iter().fold(Vec3::ZERO, |s, l| s + l.0) / lumps.len().max(1) as f32;
    for (i, &(centre, radius)) in lumps.iter().enumerate() {
        let first = mesh.sections.len();
        let first_vertex = mesh.positions.len();
        lump_of(
            &mut mesh,
            centre,
            radius * CROWN_SHELL,
            i as u32 % 8,
            &faces,
        );
        mesh.sections[first..].fill(4);
        // Bent out from the crown's middle and the lump's, as the cards' normals ([`leaf_cards`]):
        // the crown lit as one rounded mass, as near and as its impostor far (D-075). Each lump
        // lit as a sphere of its own read flatter than both (the owner's choice, 2026-10-22).
        for v in first_vertex..mesh.positions.len() {
            let p = Vec3::from_array(mesh.positions[v]);
            let bent = (p - middle).normalize_or_zero() + (p - centre).normalize_or_zero();
            if let Some(bent) = bent.try_normalize() {
                mesh.normals[v] = bent.to_array();
            }
        }
    }
    let missing = mesh.positions.len() - mesh.uvs.len();
    mesh.uvs.extend(std::iter::repeat_n([0.0, 0.0], missing));
    mesh
}

/// A crown's shell at the ladder's middle ([`grown_shells`]) as a share of its lump's radius: the
/// cards reach from 0.4 to 0.7 radii out with their own half size beyond: the whole radius makes
/// the trees' crowns 0.99–1.07 of the cards' width, the cypress's column 0.83 and the shrubs'
/// 0.78–0.95 (to tune per species by the crossing's look).
pub const CROWN_SHELL: f32 = 1.0;

/// The thinnest wood the grown plants draw, metres of radius ([`wood`]).
pub const WOOD_RADIUS: f32 = 0.05;
/// The thinnest a tree's trunk is drawn, metres of radius ([`wood`]): a tree's leader tapers to
/// its species' tip, 1.2 cm or more, while a shrub's stems (order 0 as well) are millimetres
/// thick, sticks under a pixel by the thousand on a hillside (a review, 2026-10-24).
pub const TRUNK_RADIUS: f32 = 0.01;

/// The sides of a limb's tube.
const LIMB_SIDES: u32 = 7;

/// The sides of a trunk's tube ([`wood`], order 0): its root flare's five lobes on its corners,
/// a peak on every other one. On seven, five lobes fell between the corners and came out as an
/// uneven oval at the tree's foot (#433).
const TRUNK_SIDES: u32 = 10;

/// The root flare's lobes round a trunk's foot.
const FLARE_LOBES: f32 = 5.0;

/// A tree's wood of `min_radius` or more (the grown plants' [`WOOD_RADIUS`]), section 0
/// ([`grown_mesh`]; public for a host's own stand-ins): each axis of its graph (a node
/// and the child that carries on its way, not a branch) one tapered tube of seven sides, a
/// trunk's ten ([`TRUNK_SIDES`]), closed. The owner saw holes in the trunks, the most at the bends (2026-10-21): each segment was
/// a tube of its own, open, its ends square to it and its ring turned anyhow, so a bend opened a
/// wedge on its outside and the next ring's corners left slots into the open tube.
/// - Each ring is turned from the last by the bend between them, so a straight run's line up.
/// - At a bend of under 90° the two segments share one ring, in the plane halving the bend:
///   both tubes' sides end there exactly (the mitre).
/// - A tip, or a bend too sharp to mitre, is closed by a short cone.
/// - A branch starts on its parent's axis as wide as its parent there, buried in it.
pub fn wood(mesh: &mut TriMesh, g: &TreeGraph, min_radius: f32) {
    tubes(mesh, g, LIMB_SIDES, true, |i| wood_drawn(g, i, min_radius));
}

/// Whether [`wood`] of `min_radius` draws node `i`'s segment. The trunk (the main stem, order 0)
/// goes down to [`TRUNK_RADIUS`]: a young tree's tapered under `min_radius` a little way up, and
/// its crown, lifted over the passers-by, floated over a stump (the owner, 2026-10-24: "floating
/// canopy, no trunk").
fn wood_drawn(g: &TreeGraph, i: usize, min_radius: f32) -> bool {
    let node = &g.nodes[i];
    segment(g, i) && (node.radius >= min_radius || (node.order == 0 && node.radius >= TRUNK_RADIUS))
}

/// Whether node `i` ends a segment of some length (not the root).
fn segment(g: &TreeGraph, i: usize) -> bool {
    let node = &g.nodes[i];
    node.parent != forge_flora::graph::NO_PARENT
        && node.pos.distance(g.nodes[node.parent as usize].pos) > 1e-3
}

/// The sides of a twig's tube ([`twigs`]): a tree's are 2.4 to 4 cm across (its species'
/// `tip_radius`, each graph tip standing for a bundle of shoots); at four they were square beams
/// close up (a review).
const TWIG_SIDES: u32 = 5;

/// The thinnest of a tree's wood [`shoot_mesh`] draws round, as [`wood`], metres of radius: the
/// thinner, its twigs, by [`twigs`].
pub const SHOOT_WOOD: f32 = 0.02;

/// The wood [`wood`] of `above` leaves out (all of it with `None`, a shrub's), down to `least`
/// metres of radius, as closed tubes of [`TWIG_SIDES`] sides, section 0: the twigs the shoots
/// hang from ([`shoot_mesh`]), each starting at its own radius off the wood. Closed, the cluster
/// LOD thins them with distance.
pub fn twigs(mesh: &mut TriMesh, g: &TreeGraph, above: Option<f32>, least: f32) {
    tubes(mesh, g, TWIG_SIDES, false, |i| {
        segment(g, i)
            && g.nodes[i].radius >= least
            && above.is_none_or(|min_radius| !wood_drawn(g, i, min_radius))
    });
}

/// The segments `drawn` picks as tapered tubes of `sides` sides ([`wood`]); with `flare`, a tube
/// whose parent is not drawn starts as wide as it, else at its own radius.
fn tubes(
    mesh: &mut TriMesh,
    g: &TreeGraph,
    sides: u32,
    flare: bool,
    drawn: impl Fn(usize) -> bool,
) {
    let n = g.nodes.len();
    let parent = |i: usize| g.nodes[i].parent as usize;
    // A tube's sides: the wood's trunk its own ([`TRUNK_SIDES`]), the rest `sides`.
    let sides_of = |i: usize| {
        if flare && g.nodes[i].order == 0 {
            TRUNK_SIDES
        } else {
            sides
        }
    };
    // Each drawn node's axis from its parent, and each node's way on: its drawn child that is
    // no branch (the thickest, should there be two).
    let mut axis = vec![Vec3::Y; n];
    let mut next = vec![usize::MAX; n];
    for i in (0..n).filter(|&i| drawn(i)) {
        let p = parent(i);
        axis[i] = (g.nodes[i].pos - g.nodes[p].pos).normalize();
        if !g.nodes[i].starts_branch
            && (next[p] == usize::MAX || g.nodes[i].radius > g.nodes[next[p]].radius)
        {
            next[p] = i;
        }
    }
    // Where a drawn node's tube carries on into its way on through a shared ring, of as many
    // sides.
    let mitred = |j: usize| {
        drawn(j)
            && next[j] != usize::MAX
            && axis[j].dot(axis[next[j]]) > 0.0
            && sides_of(j) == sides_of(next[j])
    };
    // The tree's own turn of its trunk's rings, so that the flare's lobes, on the corners, do not
    // stand the same way round every trunk.
    let trunk_turn = ((g.seed & 0xFFFF) as f32 / 65536.0) * std::f32::consts::TAU;
    // Each drawn node's ring direction across its axis: carried from its parent's through the
    // bend where it carries on its parent's way, else any.
    let mut across = vec![Vec3::X; n];
    for i in (0..n).filter(|&i| drawn(i)) {
        let p = parent(i);
        across[i] = if drawn(p) && next[p] == i {
            let turned = glam::Quat::from_rotation_arc(axis[p], axis[i]) * across[p];
            (turned - axis[i] * turned.dot(axis[i])).normalize()
        } else if flare && g.nodes[i].order == 0 {
            glam::Quat::from_axis_angle(axis[i], trunk_turn) * axis[i].any_orthonormal_vector()
        } else {
            axis[i].any_orthonormal_vector()
        };
    }
    // A ring's corner `k` of `count` across axis `along`, counted from `u`: its unit direction
    // from the axis.
    let corner = |u: Vec3, along: Vec3, k: u32, count: u32| {
        let t = k as f32 / count as f32 * std::f32::consts::TAU;
        u * t.cos() + along.cross(u) * t.sin()
    };
    // Node `j`'s shared ring: each corner of its own tube's end moved along its axis onto the
    // plane halving the bend into its way on, its normal between the two tubes'.
    let mitre = |j: usize| -> Vec<(Vec3, Vec3)> {
        let (a, b) = (axis[j], axis[next[j]]);
        let half = (a + b).normalize();
        let turn = glam::Quat::from_rotation_arc(a, b);
        let r = g.nodes[j].radius;
        let count = sides_of(j);
        (0..count)
            .map(|k| {
                let e = corner(across[j], a, k, count);
                let s = -r * e.dot(half) / a.dot(half);
                (g.nodes[j].pos + e * r + a * s, (e + turn * e).normalize())
            })
            .collect()
    };
    // Distance along the branch graph from the root for continuous cylindrical bark UVs (`v`).
    let mut dist = vec![0.0f32; n];
    for i in 0..n {
        let p = g.nodes[i].parent;
        if p != NO_PARENT && (p as usize) < i {
            dist[i] = dist[p as usize] + g.nodes[i].pos.distance(g.nodes[p as usize].pos);
        }
    }
    // A plain ring round `centre`, square to node `i`'s axis.
    let ring = |i: usize, centre: Vec3, r: f32, root_buttress: bool| -> Vec<(Vec3, Vec3)> {
        let count = sides_of(i);
        (0..count)
            .map(|k| {
                let theta = k as f32 / count as f32 * std::f32::consts::TAU;
                let e = corner(across[i], axis[i], k, count);
                if root_buttress {
                    // A peak on every other corner of the trunk's ten.
                    let lobe = 0.5 + 0.5 * (FLARE_LOBES * theta).cos();
                    let r_flare = r * (1.08 + 0.32 * lobe);
                    let sink = Vec3::NEG_Y * (0.08 + 0.06 * lobe);
                    (
                        centre + e * r_flare + sink,
                        (e + Vec3::Y * 0.25).normalize(),
                    )
                } else {
                    (centre + e * r, e)
                }
            })
            .collect()
    };
    for i in (0..n).filter(|&i| drawn(i)) {
        let p = parent(i);
        let is_trunk_root =
            g.nodes[p].parent == NO_PARENT && g.nodes[i].order == 0 && g.nodes[p].radius >= 0.08;
        let start = if mitred(p) && next[p] == i {
            mitre(p)
        } else if flare || drawn(p) {
            let r = g.nodes[p].radius.max(g.nodes[i].radius);
            ring(i, g.nodes[p].pos, r, is_trunk_root)
        } else {
            // A twig off wood another pass draws starts at its own radius, buried in its parent:
            // from its parent's, a 1.5 cm twig left a 15 cm limb as a horn 8 cm across (a review).
            ring(i, g.nodes[p].pos, g.nodes[i].radius, false)
        };
        let end = if mitred(i) {
            mitre(i)
        } else {
            ring(i, g.nodes[i].pos, g.nodes[i].radius, false)
        };
        // Cylindrical bark UVs: `u` wraps integer tiles around circumference, `v` runs along arc length.
        let mean_r = 0.5 * (g.nodes[p].radius + g.nodes[i].radius);
        let u_tiles = (std::f32::consts::TAU * mean_r * 0.85).round().max(1.0);
        let v0 = dist[p] * 0.85;
        let v1 = dist[i] * 0.85;
        let count = sides_of(i) as usize;
        debug_assert_eq!((start.len(), end.len()), (count, count));
        for k in 0..count {
            let l = (k + 1) % count;
            let u0 = (k as f32 / count as f32) * u_tiles;
            let u1 = ((k + 1) as f32 / count as f32) * u_tiles;
            let (p0, p1, q0, q1) = (start[k], start[l], end[k], end[l]);
            smooth_triangle_uv(
                mesh,
                [p0.0, p1.0, q1.0],
                [p0.1, p1.1, q1.1],
                [[u0, v0], [u1, v0], [u1, v1]],
                0,
            );
            smooth_triangle_uv(
                mesh,
                [p0.0, q1.0, q0.0],
                [p0.1, q1.1, q0.1],
                [[u0, v0], [u1, v1], [u0, v1]],
                0,
            );
        }
        if !mitred(i) {
            // Closed by a cone half its radius long.
            let tip = g.nodes[i].pos + axis[i] * g.nodes[i].radius * 0.5;
            let v_tip = v1 + g.nodes[i].radius * 0.5;
            for k in 0..count {
                let l = (k + 1) % count;
                let u0 = (k as f32 / count as f32) * u_tiles;
                let u1 = ((k + 1) as f32 / count as f32) * u_tiles;
                let n0 = (end[k].1 + axis[i]).normalize();
                let n1 = (end[l].1 + axis[i]).normalize();
                smooth_triangle_uv(
                    mesh,
                    [end[k].0, end[l].0, tip],
                    [n0, n1, axis[i]],
                    [[u0, v1], [u1, v1], [0.5 * (u0 + u1), v_tip]],
                    0,
                );
            }
        }
    }
}

/// A grown crown's lumps ([`grown_mesh`]), their centres and radii: its leaves gathered on a grid
/// of a sixth of its width (an eighth of a broad-leaved tree's, a third of a shrub's) or a tenth
/// of its height, whichever is larger, each cell's into one lump at their middle, kept over a
/// lifted crown's clear trunk.
pub fn crown_lumps(g: &TreeGraph, shrub: bool, broad: bool, lift: f32) -> Vec<(Vec3, f32)> {
    let width = g.crown_width();
    let cell = (width
        / if shrub {
            3.0
        } else if broad {
            8.0
        } else {
            6.0
        })
    .max(g.height() / 10.0)
    .max(0.3);
    // The leaves gathered round seeds a cell apart, not into the cells of a grid: on the grid
    // the lumps stood in layers a cell apart, and every round crown showed the same horizontal
    // bands (the owner, 2026-10-24). Each seed the first leaf not yet gathered, in the graph's
    // order (the same every run); each leaf goes to the nearest seed within a cell, those
    // further out seeding their own.
    let reach = cell * 0.6;
    let mut grid: std::collections::HashMap<(i32, i32, i32), Vec<u32>> = Default::default();
    let key = |p: Vec3| {
        let k = (p / reach).floor();
        (k.x as i32, k.y as i32, k.z as i32)
    };
    let mut seeds: Vec<Vec3> = Vec::new();
    let mut sums: Vec<(Vec3, u32, f32)> = Vec::new();
    for l in &g.leaves {
        let (kx, ky, kz) = key(l.pos);
        let mut best: Option<(u32, f32)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(list) = grid.get(&(kx + dx, ky + dy, kz + dz)) {
                        for &s in list {
                            let d = seeds[s as usize].distance_squared(l.pos);
                            if d <= reach * reach && best.is_none_or(|(_, b)| d < b) {
                                best = Some((s, d));
                            }
                        }
                    }
                }
            }
        }
        let s = match best {
            Some((s, _)) => s,
            None => {
                seeds.push(l.pos);
                sums.push((Vec3::ZERO, 0, 0.0));
                let s = (seeds.len() - 1) as u32;
                grid.entry((kx, ky, kz)).or_default().push(s);
                s
            }
        };
        let e = &mut sums[s as usize];
        e.0 += l.pos;
        e.1 += 1;
        e.2 = e.2.max(l.size);
    }
    let mean = g.leaves.len() as f32 / sums.len().max(1) as f32;
    sums.into_iter()
        .map(|(sum, n, size)| {
            let radius = cell * (0.45 + 0.35 * (n as f32 / mean).sqrt().min(1.6)) + size * 0.3;
            // Kept over a lifted crown's clear trunk: a lump round a low cluster hung below it.
            let mut centre = sum / n as f32;
            centre.y = centre.y.max(lift + radius * 0.7);
            (centre, radius)
        })
        .collect()
}

/// A crown lump's core, as a share of the lump's radius ([`grown_mesh`]): a fifth, drawn
/// darker, the shade between the cards (at 0.6 in the leaves' colour, then at half with 12 cards
/// at most a lump, the near holm oaks showed it as balls; at two fifths, once the metered
/// exposure lit the wood, as faceted green stones among the leaves; at three tenths, with the
/// leaves' detail (#346), as faceted olive balls through the gaps close up).
pub const CROWN_CORE: f32 = 0.2;

/// The sections of a plant's crown in [`grown_mesh`], its cores (1) and cards (2), which its cook
/// keeps whole (`CookOptions::keep_sections`): the shells and the impostor that take over far
/// off are made from its finest look, and the cluster LOD shrank the cores to nothing first (the
/// cards cannot simplify), so the far crowns thinned to specks before they filled out again.
pub const CROWN_SECTIONS: u32 = 1 << 1 | 1 << 2;

/// How far up (or down) a leaf card's normal may point, as its vertical component: past it the
/// card turns towards the side ([`leaf_cards`]), at least 37° off the horizontal.
const CARD_STEEP: f32 = 0.8;

/// A crown proxy's lump ([`grown_proxy`]) as a share of the lump's radius: three fifths, the
/// light nearest the cards' (#297; the village at 15:00, a fixed exposure, against the probes
/// through the cards). Under the main street's holm oaks −0.15 EV and ꟻLIP 0.074, against −0.32
/// EV and 0.099 at 0.8, +0.04 EV and 0.080 at half; the other views within +0.07 EV. Without the
/// plants in the probes at all, the street's shade was +2.45 EV.
pub const CROWN_PROXY: f32 = 0.6;

/// A crown proxy's lump for a plant whose leaves are shoots ([`shoot_proxy`]), as a share of the
/// lump's radius (D-115 step 1, 2026-12-12). Against the path tracer under the village's wood
/// (three views, linear light at one exposure), the leaves' light through the probes is 0.87 to
/// 0.89 of the path's at [`CROWN_PROXY`]'s three fifths, 0.94 to 0.95 at 0.4, 0.98 to 0.99 at
/// 0.35 and 1.03 to 1.06 at 0.3. The main street's shade under its trees, mid-afternoon: 0.05 EV
/// under the path's at three fifths, level at 0.4, 0.04 EV over at 0.35, 0.08 at 0.3; at noon
/// and mid-morning within 0.03 EV at each.
pub const SHOOT_CROWN_PROXY: f32 = 0.35;

/// Leaf cards round a crown's lump at `centre`, `radius` across (D-013), section 2, cut from
/// `spray`'s quarter of the leaf atlas (`forge_render::textures::leaves`): 6 to 16 squares (a shrub's 4),
/// their middles 0.4 to 0.7 radii out along directions spread over the sphere and turned by
/// `seed`, facing out with a tilt, their sprays growing upwards. Their normals bend out from the
/// crown's `middle` and the lump's, so the crown is lit as a rounded mass of leaves.
pub fn leaf_cards(
    mesh: &mut TriMesh,
    centre: Vec3,
    radius: f32,
    middle: Vec3,
    spray: LeafSpray,
    shrub: bool,
    seed: u32,
) {
    let ([u0, v0], [u1, v1]) = spray.uv_box();
    // Leaves near their own size: a card's half side at most 0.6 m for broad leaves (a plane's
    // 20–25 cm), 0.4 m for small and narrow ones, 0.5 m for needles; a card of 0.75 lump radii
    // drew a plane's leaves 40–60 cm wide by the eye. More cards where they are smaller, so the
    // lump keeps its cover.
    let cap = match spray {
        LeafSpray::Broad => 0.6,
        LeafSpray::Needles => 0.5,
        LeafSpray::Small | LeafSpray::Narrow => 0.4,
    };
    let half = (radius * 0.75).min(cap);
    let count = if shrub {
        4
    } else {
        (6.0 * (radius * 0.75 / half).powi(2))
            .round()
            .clamp(6.0, 16.0) as u32
    };
    let random = |k: u32, salt: u32| {
        let h = (seed.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B) ^ salt)
            .wrapping_mul(0xC2B2_AE35);
        ((h ^ (h >> 15)) & 0xFFFF) as f32 / 65535.0
    };
    let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    let spin = random(0, 1) * std::f32::consts::TAU;
    for k in 0..count {
        // A Fibonacci spiral over the sphere.
        let y = 1.0 - 2.0 * (k as f32 + 0.5) / count as f32;
        let ring = (1.0 - y * y).max(0.0).sqrt();
        let a = spin + golden * k as f32;
        let out = Vec3::new(ring * a.cos(), y, ring * a.sin());
        let tilt = out.any_orthonormal_vector();
        let tilt = (tilt * (random(k, 2) - 0.5) + out.cross(tilt) * (random(k, 3) - 0.5)) * 1.2;
        let normal = (out + tilt).normalize();
        // No card lies flat: its normal at most [`CARD_STEEP`] up or down. A lump's top and
        // bottom cards faced the sky and the ground and, seen from the side, were edges: a
        // horizontal dash in every round crown, the same in all of them (the owner, 2026-10-24).
        let normal = if normal.y.abs() > CARD_STEEP {
            let level = Vec3::new(normal.x, 0.0, normal.z);
            let level = if level.length_squared() > 1e-6 {
                level.normalize()
            } else {
                let a = spin + golden * k as f32;
                Vec3::new(a.cos(), 0.0, a.sin())
            };
            level * (1.0 - CARD_STEEP * CARD_STEEP).sqrt() + Vec3::Y * CARD_STEEP.copysign(normal.y)
        } else {
            normal
        };
        // The spray grows upwards, turned a little about the card's normal.
        let level = Vec3::Y - normal * normal.dot(Vec3::Y);
        let up = if level.length_squared() > 1e-4 {
            level.normalize()
        } else {
            normal.any_orthonormal_vector()
        };
        let turn = (random(k, 4) - 0.5) * 1.4;
        let up = glam::Quat::from_axis_angle(normal, turn) * up;
        let side = up.cross(normal);
        let at =
            centre + Vec3::new(out.x, out.y * 0.85, out.z) * radius * (0.4 + 0.3 * random(k, 5));
        let corners = [
            (at - up * half - side * half, [u0, v1]),
            (at - up * half + side * half, [u1, v1]),
            (at + up * half + side * half, [u1, v0]),
            (at + up * half - side * half, [u0, v0]),
        ];
        let missing = mesh.positions.len() - mesh.uvs.len();
        mesh.uvs.extend(std::iter::repeat_n([0.0, 0.0], missing));
        let base = mesh.positions.len() as u32;
        for (p, uv) in corners {
            let bent = ((p - middle).normalize_or_zero() + (p - centre).normalize_or_zero())
                .normalize_or(normal);
            mesh.positions.push(p.to_array());
            mesh.normals.push(bent.to_array());
            mesh.uvs.push(uv);
        }
        // Counter-clockwise seen from the normal's side.
        mesh.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        mesh.sections.extend([2, 2]);
    }
}

/// The thinnest shrub's twig [`shoot_mesh`] draws, metres of radius: its finer twigs, under its
/// leaves, would be sticks under a pixel by the thousand.
pub const SHRUB_TWIG: f32 = 0.0025;

/// How far each half of a shoot's card folds up from its stem towards its normal, radians, on
/// average ([`shoots`]): no shoot is a flat sheet.
const SHOOT_FOLD: f32 = 0.38;

/// The most shoots one twig tip carries ([`shoots`]); more than that go back along its twig.
const SHOOT_MOST: u32 = 10;

/// The most shoots one twig carries, at its tip and back along it ([`shoots`]): a young tree's
/// few tips each stand for a lot of leaves (capped at the tip alone, a young holm oak had 45 %
/// of its leaf area).
const SHOOT_ALL: u32 = 40;

/// How much a shoot's card is larger or smaller than its leaves' length makes it, at most, a
/// share ([`shoots`]): evenly spread, so its area is on average `1 + SHOOT_SPREAD² / 3` times.
const SHOOT_SPREAD: f32 = 0.25;

/// The leaf area one of `s`' shoots carries on average, m² ([`shoots`]): its variants' cards
/// (`Look::leaf` over each one's share, [`LeafSpray::shoots`]), each its cover of leaves (and of
/// its few stems), and the spread of their sizes.
fn shoot_carries(s: &Species) -> f32 {
    let mean = s
        .look
        .spray
        .shoots()
        .iter()
        .map(|&(share, cover)| (s.look.leaf / share).powi(2) * cover)
        .sum::<f32>()
        / SHOOT_VARIANTS as f32;
    mean * (1.0 + SHOOT_SPREAD * SHOOT_SPREAD / 3.0)
}

/// A grown plant's mesh with its leaves at its twigs' tips (#379, the owner, 2026-10-31: "a few
/// leaves at the end of some twigs themselves attached to the trees are enough"): a tree's
/// [`wood`] down to [`SHOOT_WOOD`] and every twig under it ([`twigs`]), a shrub's twigs of
/// [`SHRUB_TWIG`] or more, and the [`shoots`] at the tips. No lumps and no cores: the crown is
/// open where its branches are.
pub fn shoot_mesh(g: &TreeGraph, s: &Species) -> TriMesh {
    let mut mesh = TriMesh::default();
    if s.habit == Habit::Shrub {
        twigs(&mut mesh, g, None, SHRUB_TWIG);
    } else {
        wood(&mut mesh, g, SHOOT_WOOD);
        twigs(&mut mesh, g, Some(SHOOT_WOOD), 0.0);
    }
    shoots(&mut mesh, g, s);
    let missing = mesh.positions.len() - mesh.uvs.len();
    mesh.uvs.extend(std::iter::repeat_n([0.0, 0.0], missing));
    mesh
}

/// Shoots at a grown plant's twig tips, section 2, each a card cut from one of its spray's
/// shoots in the shoots' atlas (`forge_render::textures::shoot_leaves`, [`SHOOT_VARIANTS`] of
/// them, each card mirrored or not), sized so its leaves are about the species' own length
/// (`Look::leaf` over its shoot's share, [`LeafSpray::shoots`]), its stem's foot on the tip,
/// folded along its stem by about [`SHOOT_FOLD`]. As many as the species' leaf area asks
/// (`Look::leaf_area` over the crown's footprint, over the leaf area a card carries on average,
/// its shoots' cover), shared unevenly: each of the crown's branches off its limbs takes its own
/// share, some leafy, some thin, as a crown's leaves clump; a tip takes [`SHOOT_MOST`] at most
/// and the rest go back along its twig ([`SHOOT_ALL`] in all), some none. At a twig's end the
/// first shoot carries on its way and the others fan out round it at about the species' branch
/// angle, turned about its divergence; at a node a twig goes on from, all fan out. Each hangs a
/// little and faces out of the crown and up, as a shoot turns its leaves to the light, rolled its
/// own way about its stem. Their normals bend out from the crown's middle, so the crown is lit
/// as one mass of leaves.
pub fn shoots(mesh: &mut TriMesh, g: &TreeGraph, s: &Species) {
    if g.leaves.is_empty() || s.look.leaf <= 0.0 || s.look.leaf_area <= 0.0 {
        return;
    }
    let spray = s.look.spray;
    let shots = spray.shoots();
    let width = g.crown_width();
    let footprint = std::f32::consts::FRAC_PI_4 * width * width;
    let cards = s.look.leaf_area * footprint / shoot_carries(s);
    let middle = g.leaves.iter().fold(Vec3::ZERO, |m, l| m + l.pos) / g.leaves.len() as f32;
    let branch = (s.branch_angle as f32).to_radians();
    let turn = (s.divergence as f32).to_radians();
    // Each plant's own: keyed by its seed too, a tip's shoots were the same in every tree.
    let seed = (g.seed ^ (g.seed >> 32)) as u32;
    let hash = |a: u32, b: u32, salt: u32| {
        let h = (a.wrapping_mul(0x9E37_79B9)
            ^ b.wrapping_mul(0x85EB_CA6B)
            ^ salt
            ^ seed.wrapping_mul(0x27D4_EB2F))
        .wrapping_mul(0xC2B2_AE35);
        ((h ^ (h >> 15)) & 0xFFFF) as f32 / 65535.0
    };
    // The branch off a limb (or the limb, or the trunk) a node grows on: the first node of its
    // highest ancestor of order 2 or less.
    let clump = |mut i: usize| {
        let floor = g.nodes[i].order.min(2);
        while g.nodes[i].parent != NO_PARENT && g.nodes[g.nodes[i].parent as usize].order >= floor {
            i = g.nodes[i].parent as usize;
        }
        i as u32
    };
    let vigour: Vec<f32> = g
        .leaves
        .iter()
        .map(|l| 0.4 + 1.2 * hash(clump(l.node as usize), 0, 0x636c_756d))
        .collect();
    let total: f32 = vigour.iter().sum();
    let mut goes_on = vec![false; g.nodes.len()];
    for n in &g.nodes {
        if n.parent != NO_PARENT {
            goes_on[n.parent as usize] = true;
        }
    }
    for (t, l) in g.leaves.iter().enumerate() {
        let random = |k: u32, salt: u32| hash(t as u32, k, salt);
        let per = cards * vigour[t] / total;
        let count = (per.floor() as u32 + u32::from(random(0, 1) < per.fract())).min(SHOOT_ALL);
        // The way back along its twig, for the shoots past the tip's own.
        let node = &g.nodes[l.node as usize];
        let back = if node.parent == NO_PARENT {
            Vec3::ZERO
        } else {
            g.nodes[node.parent as usize].pos - node.pos
        };
        let twig = l.dir.normalize_or(Vec3::Y);
        let out = ((l.pos - middle) * Vec3::new(1.0, 0.6, 1.0)).normalize_or(Vec3::Y);
        let perp = twig.any_orthonormal_vector();
        let spin = random(0, 2) * std::f32::consts::TAU;
        let end = !goes_on.get(l.node as usize).copied().unwrap_or(false);
        for j in 0..count {
            let at = if j < SHOOT_MOST {
                l.pos
            } else {
                l.pos + back * (0.15 + 0.75 * random(j, 11))
            };
            let tilt = if j == 0 && end {
                (5.0 + 30.0 * random(j, 3)).to_radians()
            } else {
                branch * (0.6 + 0.7 * random(j, 3))
            };
            let around = spin + j as f32 * turn + 1.2 * (random(j, 4) - 0.5);
            let side_way = glam::Quat::from_axis_angle(twig, around) * perp;
            let bend = side_way.cross(twig).normalize_or(perp);
            let axis = glam::Quat::from_axis_angle(bend, tilt) * twig;
            // Hanging a little under its own weight.
            let axis = (axis - Vec3::Y * 0.3 * random(j, 5)).normalize_or(twig);
            let want = (out + Vec3::Y * 0.8).normalize();
            let normal = (want - axis * want.dot(axis)).normalize_or(axis.any_orthonormal_vector());
            // Rolled its own way about its stem: shoots facing the light all square to it read
            // as one card repeated.
            let normal = glam::Quat::from_axis_angle(axis, 1.6 * (random(j, 9) - 0.5)) * normal;
            let across = axis.cross(normal);
            let variant = ((random(j, 7) * SHOOT_VARIANTS as f32) as u32).min(SHOOT_VARIANTS - 1);
            let size = 1.0 + SHOOT_SPREAD * (2.0 * random(j, 6) - 1.0);
            let length = s.look.leaf / shots[variant as usize].0 * size;
            let half = length * 0.5;
            let fold = SHOOT_FOLD * (0.4 + 1.2 * random(j, 10));
            let (fold_cos, fold_sin) = (fold.cos(), fold.sin());
            let left = (-across * fold_cos + normal * fold_sin) * half;
            let right = (across * fold_cos + normal * fold_sin) * half;
            let foot = at - axis * 0.08 * length;
            let up = axis * length;
            let ([mut u0, v0], [mut u1, v1]) = spray.shoot_uv_box(variant);
            if random(j, 8) < 0.5 {
                std::mem::swap(&mut u0, &mut u1);
            }
            let um = (u0 + u1) * 0.5;
            // The stem down the card's middle, its foot over the middle of the cell's `v1` edge.
            let corners = [
                (foot + left, [u0, v1]),
                (foot, [um, v1]),
                (foot + up, [um, v0]),
                (foot + left + up, [u0, v0]),
                (foot + right, [u1, v1]),
                (foot + right + up, [u1, v0]),
            ];
            let missing = mesh.positions.len() - mesh.uvs.len();
            mesh.uvs.extend(std::iter::repeat_n([0.0, 0.0], missing));
            let base = mesh.positions.len() as u32;
            for (p, uv) in corners {
                let bent = ((p - middle).normalize_or(normal) * 2.0 + normal).normalize_or(normal);
                mesh.positions.push(p.to_array());
                mesh.normals.push(bent.to_array());
                mesh.uvs.push(uv);
            }
            // Counter-clockwise seen from the normal's side, as [`leaf_cards`]' squares: the left
            // half, then the right.
            mesh.indices.extend([
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
                base + 1,
                base + 4,
                base + 5,
                base + 1,
                base + 5,
                base + 2,
            ]);
            mesh.sections.extend([2, 2, 2, 2]);
        }
    }
}

/// A triangle with a normal and UV per corner, turned so it faces along the normals' sum.
fn smooth_triangle_uv(
    mesh: &mut TriMesh,
    mut p: [Vec3; 3],
    mut n: [Vec3; 3],
    mut uv: [[f32; 2]; 3],
    section: u8,
) {
    if (p[1] - p[0]).cross(p[2] - p[0]).dot(n[0] + n[1] + n[2]) < 0.0 {
        p.swap(1, 2);
        n.swap(1, 2);
        uv.swap(1, 2);
    }
    let missing = mesh.positions.len() - mesh.uvs.len();
    mesh.uvs.extend(std::iter::repeat_n([0.0, 0.0], missing));
    let base = mesh.positions.len() as u32;
    for ((q, m), t) in p.into_iter().zip(n).zip(uv) {
        mesh.positions.push(q.to_array());
        mesh.normals.push(m.to_array());
        mesh.uvs.push(t);
    }
    mesh.indices.extend([base, base + 1, base + 2]);
    mesh.sections.push(section);
}

/// A triangle with a normal per corner, turned so it faces along their sum.
fn smooth_triangle(mesh: &mut TriMesh, mut p: [Vec3; 3], mut n: [Vec3; 3], section: u8) {
    if (p[1] - p[0]).cross(p[2] - p[0]).dot(n[0] + n[1] + n[2]) < 0.0 {
        p.swap(1, 2);
        n.swap(1, 2);
    }
    let base = mesh.positions.len() as u32;
    for (q, m) in p.into_iter().zip(n) {
        mesh.positions.push(q.to_array());
        mesh.normals.push(m.to_array());
    }
    mesh.indices.extend([base, base + 1, base + 2]);
    mesh.sections.push(section);
}

/// A tapering seven-sided limb from `a` (radius `ra`) to `b` (radius `rb`), section 0.
pub fn limb(mesh: &mut TriMesh, a: Vec3, b: Vec3, ra: f32, rb: f32) {
    let axis = (b - a).normalize();
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    let sides = 7;
    let ring = |k: u32| {
        let t = k as f32 / sides as f32 * std::f32::consts::TAU;
        u * t.cos() + v * t.sin()
    };
    for k in 0..sides {
        let (d0, d1) = (ring(k), ring(k + 1));
        let (p0, p1) = (a + d0 * ra, a + d1 * ra);
        let (q0, q1) = (b + d0 * rb, b + d1 * rb);
        smooth_triangle(mesh, [p0, p1, q1], [d0, d1, d1], 0);
        smooth_triangle(mesh, [p0, q1, q0], [d0, d1, d0], 0);
    }
}

/// A crown's lump round `centre`, about `radius` across, a little flattened, its surface
/// rippled by `seed`; section 1.
pub fn lump(mesh: &mut TriMesh, centre: Vec3, radius: f32, seed: u32) {
    lump_of(mesh, centre, radius, seed, &icosphere());
}

/// [`lump`] on the faces `faces` (unit directions): an [`icosahedron`]'s 20 for a shrub's.
pub fn lump_of(mesh: &mut TriMesh, centre: Vec3, radius: f32, seed: u32, faces: &[[Vec3; 3]]) {
    let s = seed as f32 * 1.7;
    let place = |d: Vec3| {
        let d = d.normalize();
        let bump = 1.0
            + 0.09 * (d.x * 7.3 + d.y * 3.1 + d.z * 5.7 + s).sin()
            + 0.05 * (d.x * 13.1 - d.z * 11.3 + s * 2.3).sin();
        (
            centre + Vec3::new(d.x, d.y * 0.85, d.z) * radius * bump,
            Vec3::new(d.x, d.y / 0.85, d.z).normalize(),
        )
    };
    for &tri in faces {
        let p = tri.map(place);
        smooth_triangle(mesh, p.map(|q| q.0), p.map(|q| q.1), 1);
    }
}

/// An icosahedron's 20 faces, their corners as directions (not of unit length).
pub fn icosahedron() -> Vec<[Vec3; 3]> {
    let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let v: [Vec3; 12] = [
        Vec3::new(-1.0, t, 0.0),
        Vec3::new(1.0, t, 0.0),
        Vec3::new(-1.0, -t, 0.0),
        Vec3::new(1.0, -t, 0.0),
        Vec3::new(0.0, -1.0, t),
        Vec3::new(0.0, 1.0, t),
        Vec3::new(0.0, -1.0, -t),
        Vec3::new(0.0, 1.0, -t),
        Vec3::new(t, 0.0, -1.0),
        Vec3::new(t, 0.0, 1.0),
        Vec3::new(-t, 0.0, -1.0),
        Vec3::new(-t, 0.0, 1.0),
    ];
    let faces: [[usize; 3]; 20] = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    faces.iter().map(|f| [v[f[0]], v[f[1]], v[f[2]]]).collect()
}

/// An icosahedron's faces, each cut in four: 80 triangles of unit directions.
pub fn icosphere() -> Vec<[Vec3; 3]> {
    let mut out = Vec::with_capacity(80);
    for [a, b, c] in icosahedron() {
        let (ab, bc, ca) = ((a + b) * 0.5, (b + c) * 0.5, (c + a) * 0.5);
        out.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D-114: a crown's lumps gather into a few spheres, the same each time, that hold every
    /// lump's centre between them; and their extinction gives the crown its leaf area's optical
    /// depth straight down, on average over its footprint.
    #[test]
    fn a_crowns_spheres_gather_its_lumps_and_keep_its_leaf_area() {
        // A flat crown of 100 lumps, 10 m across: a grid of them on two levels.
        let lumps: Vec<(Vec3, f32)> = (0..100)
            .map(|k| {
                let (i, j) = ((k % 10) as f32, (k / 10 % 5) as f32);
                (
                    Vec3::new(i - 4.5, 6.0 + (k / 50) as f32, j * 2.0 - 4.0),
                    0.9,
                )
            })
            .collect();
        let spheres = crown_spheres(&lumps, 8);
        assert_eq!(spheres.len(), 8);
        assert_eq!(spheres, crown_spheres(&lumps, 8));
        assert_eq!(crown_spheres(&lumps[..5], 8).len(), 1);
        assert!(crown_spheres(&[], 8).is_empty());
        for &(p, _) in &lumps {
            assert!(
                spheres.iter().any(|s| s.0.distance(p) <= s.1),
                "a lump at {p} in no sphere"
            );
        }
        // The mean, over the crown's footprint, of a vertical line's chords through the spheres,
        // times the extinction: the optical depth of the leaf area index (3) at G = 0.5.
        let crown = 10.0;
        let extinction = crown_extinction(&spheres, 3.0, crown);
        let (mut depth, mut inside) = (0.0_f64, 0_u32);
        let n = 200;
        for a in 0..n {
            for b in 0..n {
                let (x, z) = (
                    (a as f32 + 0.5) / n as f32 * 20.0 - 10.0,
                    (b as f32 + 0.5) / n as f32 * 20.0 - 10.0,
                );
                let chords: f32 = spheres
                    .iter()
                    .map(|s| {
                        let d2 = (s.0.x - x).powi(2) + (s.0.z - z).powi(2);
                        2.0 * (s.1 * s.1 - d2).max(0.0).sqrt()
                    })
                    .sum();
                depth += f64::from(chords * extinction);
                inside += u32::from(x * x + z * z <= crown * crown * 0.25);
            }
        }
        // Over the footprint's area (a disc 10 m across), whatever the spheres overhang.
        let mean = depth / f64::from(inside);
        assert!((mean - 1.5).abs() < 0.03, "mean optical depth {mean}");
        assert_eq!(crown_extinction(&[], 3.0, crown), 0.0);
    }

    /// The forest's grown plants keep to their budgets: a tree 40 000 triangles at most, a
    /// shrub 1 500 (the full graphs' run to 250 000), each proxy fewer than its plant.
    #[test]
    fn the_grown_plants_keep_their_budgets() {
        for (sp, s) in forge_flora::species::mediterranean().iter().enumerate() {
            let shrub = s.habit == Habit::Shrub;
            for k in 0..forge_flora::grow::INDIVIDUALS {
                let plant = grow_plant(s, &forge_flora::grow::individual(s, sp as u16, k));
                let (m, proxy) = (plant.mesh.triangle_count(), plant.proxy.triangle_count());
                let budget = if shrub { 1_500 } else { 40_000 };
                println!("{} {k}: {m} triangles, its proxy {proxy}", s.id);
                assert!(m > 0 && m <= budget, "{} {k}: {m} triangles", s.id);
                assert!(
                    proxy > 0 && proxy < m,
                    "{} {k}: a proxy of {proxy} triangles",
                    s.id
                );
            }
        }
    }

    /// D-115 step 1: a plant whose leaves are shoots is met by the probes' rays as its lumps at
    /// [`SHOOT_CROWN_PROXY`] of their radius, the lumps' plant as before at [`CROWN_PROXY`]: the
    /// same lumps and the same wood, each crown shell's area the square of the shares' ratio.
    #[test]
    fn a_crown_of_shoots_has_a_smaller_proxy_of_the_same_lumps() {
        let species = forge_flora::species::mediterranean();
        for (sp, s) in species.iter().enumerate() {
            let conditions = forge_flora::grow::individual(s, sp as u16, 5);
            let lumps = grow_plant_with(s, &conditions, Leaves::Lumps);
            let shoots = grow_plant_with(s, &conditions, Leaves::Shoots);
            // The area of a mesh's triangles in `section`.
            let area = |mesh: &TriMesh, section: u8| -> f32 {
                (0..mesh.sections.len())
                    .filter(|&t| mesh.sections[t] == section)
                    .map(|t| {
                        let p = [0, 1, 2]
                            .map(|c| Vec3::from(mesh.positions[mesh.indices[t * 3 + c] as usize]));
                        0.5 * (p[1] - p[0]).cross(p[2] - p[0]).length()
                    })
                    .sum()
            };
            assert_eq!(
                lumps.proxy.triangle_count(),
                shoots.proxy.triangle_count(),
                "{}",
                s.id
            );
            assert_eq!(
                area(&lumps.proxy, 0),
                area(&shoots.proxy, 0),
                "{}: the wood",
                s.id
            );
            let ratio = area(&shoots.proxy, 3) / area(&lumps.proxy, 3);
            let want = (SHOOT_CROWN_PROXY / CROWN_PROXY).powi(2);
            assert!(
                (ratio / want - 1.0).abs() < 1e-3,
                "{}: {ratio} for {want}",
                s.id
            );
            // The stand-ins the far shadows and the shells keep are the lumps' either way.
            assert_eq!(lumps.shadow.positions, shoots.shadow.positions, "{}", s.id);
            assert_eq!(lumps.shells.positions, shoots.shells.positions, "{}", s.id);
        }
    }

    /// A plant's shoot mesh (#379) is sound: finite places, unit normals, texture coordinates
    /// inside the atlas, a section per triangle; its shoots carry the leaf area its species asks
    /// over its crown's footprint (each card's area times its picture's cover, the picture read
    /// from its texture coordinates), less what the twigs' cap leaves out; and it keeps to a
    /// budget.
    #[test]
    fn the_shoot_meshes_are_sound_and_carry_their_leaf_area() {
        let mut wrong = String::new();
        for (sp, s) in forge_flora::species::mediterranean().iter().enumerate() {
            let shrub = s.habit == Habit::Shrub;
            for k in 0..forge_flora::grow::INDIVIDUALS {
                let g = forge_flora::grow(s, &forge_flora::grow::individual(s, sp as u16, k));
                let m = shoot_mesh(&g, s);
                let what = format!("{} {k}", s.id);
                assert_eq!(m.normals.len(), m.positions.len(), "{what}");
                assert_eq!(m.uvs.len(), m.positions.len(), "{what}");
                assert_eq!(m.sections.len() * 3, m.indices.len(), "{what}");
                assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
                assert!(
                    m.positions.iter().flatten().all(|c| c.is_finite()),
                    "{what}"
                );
                assert!(
                    m.normals
                        .iter()
                        .all(|&n| (Vec3::from(n).length() - 1.0).abs() < 1e-3),
                    "{what}"
                );
                assert!(
                    m.uvs.iter().flatten().all(|c| c.is_finite() && *c >= 0.0),
                    "{what}"
                );
                // Each card's four triangles in a row: its area, and its picture's column from
                // the least `u` it reads (mirrored or not), with atlas UVs strictly inside [0, 1].
                let cards: Vec<usize> = (0..m.sections.len())
                    .filter(|&t| m.sections[t] == 2)
                    .collect();
                for &t in &cards {
                    for c in 0..3 {
                        let uv = m.uvs[m.indices[t * 3 + c] as usize];
                        assert!(
                            (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]),
                            "{what} card uv out of [0, 1]: {uv:?}"
                        );
                    }
                }
                let mut area = 0.0;
                for card in cards.as_chunks::<4>().0 {
                    let (mut size, mut u) = (0.0, 1.0_f32);
                    for &t in card {
                        let v = [0, 1, 2].map(|c| m.indices[t * 3 + c] as usize);
                        let p = v.map(|i| Vec3::from(m.positions[i]));
                        size += 0.5 * (p[1] - p[0]).cross(p[2] - p[0]).length();
                        u = v.iter().fold(u, |u, &i| u.min(m.uvs[i][0]));
                    }
                    let variant = ((u * SHOOT_VARIANTS as f32) as usize).min(3);
                    area += size * s.look.spray.shoots()[variant].1;
                }
                let cards = cards.len() / 4;
                let width = g.crown_width();
                let share = area / (s.look.leaf_area * std::f32::consts::FRAC_PI_4 * width * width);
                let triangles = m.triangle_count();
                let line = format!(
                    "{what}: {triangles} triangles, {cards} shoots, {share:.2} of the leaf area\n"
                );
                print!("{line}");
                // The prototype's cost, about ten times the lumps' (a grown holm oak 232 000,
                // its leaf cards three quarters): cutting it comes before it is the default (#379).
                let budget = if shrub { 20_000 } else { 250_000 };
                // Each card's picture and size drawn at random: a few dozen stray by a sixth.
                let noise = 1.0 / (cards.max(1) as f32).sqrt();
                if !(0.8 - noise..=1.05 + noise).contains(&share) || triangles > budget {
                    wrong += &line;
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong}");
    }

    /// A twig off wood the shoot mesh's other pass draws starts at its own radius, inside the
    /// wood: from its parent's, a 1 cm twig off a 15 cm limb stood out of it as a horn (a
    /// review). Its wood's pass ([`wood`]) still flares a tube from its parent's width.
    #[test]
    fn a_twig_off_the_wood_starts_at_its_own_radius() {
        let node = |pos: Vec3, parent: u32, radius: f32, order: u8| forge_flora::graph::Node {
            pos,
            parent,
            radius,
            order,
            starts_branch: order > 0,
        };
        let g = TreeGraph {
            species: "test".into(),
            age: 1.0,
            seed: 0,
            nodes: vec![
                node(Vec3::ZERO, NO_PARENT, 0.15, 0),
                node(Vec3::Y, 0, 0.15, 0),
                node(Vec3::new(0.3, 1.2, 0.0), 1, 0.01, 1),
            ],
            leaves: Vec::new(),
        };
        let mut mesh = TriMesh::default();
        twigs(&mut mesh, &g, Some(SHOOT_WOOD), 0.0);
        assert!(mesh.triangle_count() > 0);
        // Its farthest from its axis: its radius, its closing cone's tip on the axis.
        let (a, b) = (g.nodes[1].pos, g.nodes[2].pos);
        let along = (b - a).normalize();
        for &p in &mesh.positions {
            let p = Vec3::from(p) - a;
            let off = (p - along * p.dot(along)).length();
            assert!(off <= 0.0101, "a twig's corner {off} m off its axis");
        }
        let mut flared = TriMesh::default();
        wood(&mut flared, &g, 0.005);
        assert!(flared.positions.iter().any(|&p| {
            let p = Vec3::from(p) - a;
            (p - along * p.dot(along)).length() > 0.1
        }));
    }

    /// A tree cooked with its crown kept whole ([`CROWN_SECTIONS`]) holds every core and card
    /// triangle in its coarsest cut, where the default cook shrinks the cores (the owner,
    /// 2026-10-25: far crowns thinned to specks); its wood still simplifies.
    #[test]
    fn a_kept_crown_reaches_the_coarsest_cut_whole() {
        use crate::meshlet::{CookOptions, MeshletMesh, triangle_section};
        let species = forge_flora::species::mediterranean();
        let (sp, s) = species
            .iter()
            .enumerate()
            .find(|(_, s)| s.habit != Habit::Shrub)
            .expect("a tree");
        let plant = grow_plant(s, &forge_flora::grow::individual(s, sp as u16, 0));
        // Each section's triangles at level 0 and in the roots (the cut drawn from afar).
        let counts = |options: CookOptions| {
            let built = MeshletMesh::build_with(&plant.mesh, options);
            let count = |root: bool, section: u32| -> usize {
                built
                    .meshlets
                    .iter()
                    .filter(|m| {
                        if root {
                            m.parent_error.is_infinite()
                        } else {
                            m.lod_level == 0
                        }
                    })
                    .map(|m| {
                        (0..m.triangle_count)
                            .filter(|&t| triangle_section(m.section, t) == section)
                            .count()
                    })
                    .sum()
            };
            [0, 1, 2].map(|section| (count(false, section), count(true, section)))
        };
        let kept = counts(CookOptions {
            keep_sections: CROWN_SECTIONS,
            ..CookOptions::default()
        });
        let plain = counts(CookOptions::default());
        assert_eq!(kept[1].0, kept[1].1, "the cores, kept");
        assert_eq!(kept[2].0, kept[2].1, "the cards, kept");
        assert!(kept[0].1 < kept[0].0, "the wood simplifies: {:?}", kept[0]);
        assert!(
            plain[1].1 < plain[1].0,
            "the cores shrink uncut: {:?}",
            plain[1]
        );
    }

    /// The ladder's middle (D-075, #302): the shells hold the crown's outline where the cards
    /// hand over (their crown's width 0.75 to 1.2 of the cards'), in fewer triangles than the
    /// drawn plant, the wood and the crown's sections only.
    #[test]
    fn the_crown_shells_keep_the_crown_s_outline() {
        let width = |mesh: &TriMesh, section: u8| {
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for (t, &s) in mesh.sections.iter().enumerate() {
                if s != section {
                    continue;
                }
                for &i in &mesh.indices[3 * t..3 * t + 3] {
                    let p = Vec3::from(mesh.positions[i as usize]);
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
            (hi.x - lo.x).max(hi.z - lo.z)
        };
        for (sp, s) in forge_flora::species::mediterranean().iter().enumerate() {
            let (shrub, broad) = (s.habit == Habit::Shrub, s.foliage == Foliage::Broad);
            let conditions = forge_flora::grow::individual(s, sp as u16, 0);
            let graph = forge_flora::grow(s, &conditions);
            let lift = conditions.pruning.lift as f32;
            let drawn = grown_mesh(&graph, shrub, broad, lift, s.look.spray);
            let shells = grown_shells(&graph, shrub, broad, lift);
            assert!(shells.sections.iter().all(|&s| s == 0 || s == 4));
            assert!(
                shells.triangle_count() < drawn.triangle_count(),
                "{}: {} triangles against {}",
                s.id,
                shells.triangle_count(),
                drawn.triangle_count()
            );
            let (cards, crown) = (width(&drawn, 2), width(&shells, 4));
            assert!(
                (0.75..1.2).contains(&(crown / cards)),
                "{}: the shells {crown:.2} m across, the cards {cards:.2} m",
                s.id
            );
            // Their normals bend out from the crown's middle, as the cards' do: a lump's inner
            // side, facing the middle, lit as the crown's outside it belongs to.
            let shell: Vec<usize> = shells
                .indices
                .chunks(3)
                .zip(&shells.sections)
                .filter(|(_, section)| **section == 4)
                .flat_map(|(t, _)| t.iter().map(|&i| i as usize))
                .collect();
            let middle = shell
                .iter()
                .fold(Vec3::ZERO, |m, &i| m + Vec3::from(shells.positions[i]))
                / shell.len() as f32;
            let outward = shell
                .iter()
                .filter(|&&i| {
                    let n = Vec3::from(shells.normals[i]);
                    (n.length() - 1.0).abs() < 1e-3
                        && n.dot(Vec3::from(shells.positions[i]) - middle) > 0.0
                })
                .count();
            assert!(
                outward as f32 > 0.97 * shell.len() as f32,
                "{}: {outward} of {} shell normals face out of the crown",
                s.id,
                shell.len()
            );
        }
    }

    /// A young tree's trunk reaches its crown (the owner, 2026-10-24: "floating canopy, no
    /// trunk"), and a shrub's millimetre stems are not drawn (sticks under a pixel by the
    /// thousand).
    #[test]
    fn young_trunks_reach_their_crowns_and_shrub_stems_stay_undrawn() {
        let all = forge_flora::species::mediterranean();
        for s in &all {
            let young = forge_flora::grow(s, &forge_flora::Conditions::new(s.maturity * 0.25, 1));
            let mut mesh = TriMesh::default();
            wood(&mut mesh, &young, WOOD_RADIUS);
            if s.habit == Habit::Shrub {
                let thin = young.nodes.iter().all(|n| n.radius < TRUNK_RADIUS);
                assert!(
                    !thin || mesh.positions.is_empty(),
                    "{}: {} wood vertices from stems under a centimetre",
                    s.id,
                    mesh.positions.len()
                );
                continue;
            }
            let top = mesh.positions.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
            let lowest = young
                .leaves
                .iter()
                .map(|l| l.pos.y)
                .fold(f32::MAX, f32::min);
            assert!(
                top >= lowest,
                "{}: the wood stops at {top:.2} m, the lowest leaves at {lowest:.2}",
                s.id
            );
        }
    }

    /// The trees' wood is closed (the owner: holes in the trunks, the most at the bends): its
    /// corners welded within 0.1 mm, each edge is two triangles' but the rings where an axis
    /// starts (a branch's, buried in its parent; a stem's, at the ground).
    #[test]
    fn the_trees_wood_has_no_holes() {
        for (sp, s) in forge_flora::species::mediterranean().iter().enumerate() {
            if s.habit == Habit::Shrub {
                continue;
            }
            for k in 0..forge_flora::grow::INDIVIDUALS {
                let graph = forge_flora::grow(s, &forge_flora::grow::individual(s, sp as u16, k));
                let mut mesh = TriMesh::default();
                wood(&mut mesh, &graph, WOOD_RADIUS);
                let key = |i: u32| {
                    (Vec3::from(mesh.positions[i as usize]) * 1e4)
                        .round()
                        .as_ivec3()
                };
                let mut edges = std::collections::HashMap::new();
                for t in mesh.indices.chunks(3) {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        let (a, b) = (key(a).to_array(), key(b).to_array());
                        *edges
                            .entry(if a < b { (a, b) } else { (b, a) })
                            .or_insert(0) += 1;
                    }
                }
                let open = edges.values().filter(|&&c| c == 1).count();
                // The axes' starts: each drawn node but the way on of a drawn parent (its
                // thickest drawn child that is no branch) bending under 90° into it.
                let nodes = &graph.nodes;
                let drawn = |i: usize| {
                    nodes[i].parent != forge_flora::graph::NO_PARENT
                        && (nodes[i].radius >= WOOD_RADIUS
                            || (nodes[i].order == 0 && nodes[i].radius >= TRUNK_RADIUS))
                        && nodes[i].pos.distance(nodes[nodes[i].parent as usize].pos) > 1e-3
                };
                let along =
                    |i: usize| (nodes[i].pos - nodes[nodes[i].parent as usize].pos).normalize();
                let mut way_on = vec![usize::MAX; nodes.len()];
                for i in (0..nodes.len()).filter(|&i| drawn(i) && !nodes[i].starts_branch) {
                    let p = nodes[i].parent as usize;
                    if way_on[p] == usize::MAX || nodes[i].radius > nodes[way_on[p]].radius {
                        way_on[p] = i;
                    }
                }
                let starts: Vec<usize> = (0..nodes.len())
                    .filter(|&i| drawn(i))
                    .filter(|&i| {
                        let p = nodes[i].parent as usize;
                        !(drawn(p) && way_on[p] == i && along(p).dot(along(i)) > 0.0)
                    })
                    .collect();
                // Each start's ring: a trunk's of its own sides (#433).
                let edges_at_starts: usize = starts
                    .iter()
                    .map(|&i| {
                        if nodes[i].order == 0 {
                            TRUNK_SIDES
                        } else {
                            LIMB_SIDES
                        }
                    } as usize)
                    .sum();
                assert!(
                    open <= edges_at_starts,
                    "{} {k}: {open} open edges, {} axes' starts",
                    s.id,
                    starts.len()
                );
            }
        }
    }
}
