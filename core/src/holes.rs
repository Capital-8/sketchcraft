//! Holes (#1021): a solid marked as a hole is see-through and is left out of exports and renders; `cut_holes` joins the
//! solids picked with it, cuts the holes out, and leaves one group that remembers what it was made of. Ungrouping that
//! group gives the shapes back, where the group now stands.
//!
//! What a group remembers is not part of the model: nothing draws, exports or measures it. An older version reads the
//! file, leaves the memory out and shows the cut shape.

use crate::csg::{self, Op};
use crate::model::{Edge, Face, Group, Id, Lookup, Material, Model, Vertex};
use anyhow::{bail, Result};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// How solid a hole looks in the view.
pub(crate) const HOLE_LOOK: f32 = 0.3;
/// The most a group may remember (points, edges and faces), and how many times over a cut group may be cut again and
/// still give every step back.
const MAX_KEPT: usize = 200_000;
const MAX_NESTED: usize = 6;
const MAX_SHAPES: usize = 1000;
/// How long a person's own cut may take: the window waits for it, and a very detailed one also fills the memory.
pub(crate) const CUT_SECONDS: std::time::Duration = std::time::Duration::from_secs(90);

/// The shapes a cut group was made of. Ids are places in these lists: a face's corners and an edge's ends in `points`,
/// their group in `groups`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Shapes {
    points: Vec<([f64; 3], Id)>,
    edges: Vec<Edge>,
    faces: Vec<Face>,
    groups: Vec<Group>,
    /// the plain colour of each material they wear, should the model no longer have it
    #[serde(default)]
    colors: BTreeMap<String, [f32; 3]>,
}

/// What a cut group remembers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Kept {
    shapes: Arc<Shapes>,
    /// the moves, turns and scaling since it was cut (column-major)
    frame: [f64; 16],
    /// `Model::part_print` when it was cut
    print: u64,
}

impl PartialEq for Kept {
    fn eq(&self, o: &Self) -> bool {
        self.frame == o.frame && self.print == o.print && (Arc::ptr_eq(&self.shapes, &o.shapes) || self.shapes == o.shapes)
    }
}

impl Kept {
    /// How many shapes it was made of.
    pub fn len(&self) -> usize {
        self.shapes.groups.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shapes.groups.is_empty()
    }

    /// Points, edges and faces it holds, those of a cut group among its shapes too.
    pub(crate) fn count(&self) -> usize {
        let s = &self.shapes;
        s.points.len() + s.edges.len() + s.faces.len() + s.groups.iter().filter_map(|g| g.kept.as_ref()).map(Kept::count).sum::<usize>()
    }

    /// About how many bytes it takes in a file, on the high side.
    pub(crate) fn size_estimate(&self) -> usize {
        let s = &self.shapes;
        let faces: usize = s.faces.iter().map(|f| 200 + 12 * (f.outer.len() + f.holes.iter().map(Vec::len).sum::<usize>()) + f.data_estimate()).sum();
        600 + s.points.len() * 90 + s.edges.len() * 110 + faces + s.groups.iter().map(|g| 900 + 6 * g.name.len() + g.kept.as_ref().map_or(0, Kept::size_estimate)).sum::<usize>() + s.colors.keys().map(|k| 80 + 6 * k.len()).sum::<usize>()
    }

    pub(crate) fn text_bytes(&self) -> usize {
        self.shapes.groups.iter().map(|g| g.name.len() + g.tag.as_ref().map_or(0, String::len) + g.kept.as_ref().map_or(0, Kept::text_bytes)).sum::<usize>() + self.shapes.colors.keys().map(String::len).sum::<usize>()
    }

    pub(crate) fn moved(&self, t: DMat4) -> Kept {
        Kept { frame: (t * DMat4::from_cols_array(&self.frame)).to_cols_array(), ..self.clone() }
    }

    fn depth(&self) -> usize {
        1 + self.shapes.groups.iter().filter_map(|g| g.kept.as_ref()).map(Kept::depth).max().unwrap_or(0)
    }

    /// Every number in range and every place in a list there: it can come from a file.
    fn sane(&self) -> bool {
        let s = &self.shapes;
        let t = DMat4::from_cols_array(&self.frame);
        let (points, groups) = (s.points.len(), s.groups.len());
        let point = |i: &Id| (*i as usize) < points;
        let within = |g: &Option<Id>| g.is_some_and(|g| (g as usize) < groups);
        let ring = |l: &Vec<Id>| l.len() >= 3 && l.iter().all(point);
        groups > 0
            && groups <= MAX_SHAPES
            && self.count() <= MAX_KEPT
            && self.frame.iter().all(|&x| crate::model::sane(x))
            && self.frame[3] == 0.0
            && self.frame[7] == 0.0
            && self.frame[11] == 0.0
            && self.frame[15] == 1.0
            && t.determinant().abs() > 1e-18
            && s.points.iter().all(|(p, g)| crate::model::sane3(DVec3::from(*p)) && (*g as usize) < groups && crate::model::sane3(t.transform_point3(DVec3::from(*p))))
            && s.edges.iter().all(|e| point(&e.a) && point(&e.b) && e.a != e.b && within(&e.group))
            && s.faces.iter().all(|f| ring(&f.outer) && f.holes.iter().all(ring) && within(&f.group) && f.data_sane())
            && s.groups.iter().all(|g| g.parent.is_none())
            && s.colors.values().flatten().all(|c| (0.0..=1.0).contains(c))
    }
}

/// A memory in a file that can't be read is dropped, never fatal: the cut shape is all that matters, and it is kept.
pub(crate) fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Kept>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| serde_json::from_value::<Kept>(v).ok()).filter(|k| k.sane() && k.depth() <= MAX_NESTED))
}

impl Model {
    /// Any group marked as a hole, in the model or in a component.
    pub(crate) fn has_holes(&self) -> bool {
        self.groups.values().any(|g| g.hole) || self.definitions.values().any(|d| d.model.has_holes())
    }

    /// How many holes are not cut yet, those in components counted once.
    pub(crate) fn hole_count(&self) -> usize {
        self.groups.values().filter(|g| g.hole).count() + self.definitions.values().map(|d| d.model.hole_count()).sum::<usize>()
    }

    /// Mark groups as holes, or as solids again. A hole must be a closed solid of its own.
    pub(crate) fn mark_holes(&mut self, ids: &[Id], on: bool) -> Result<()> {
        self.check_unlocked(ids)?;
        for &id in ids {
            self.check_deadline()?;
            if !self.groups.contains_key(&id) {
                bail!("only a group can be a hole: {id} is not one (group it first)");
            }
            if on {
                self.lone_solid(id)?;
            }
        }
        for id in ids {
            self.groups.get_mut(id).unwrap().hole = on;
        }
        Ok(())
    }

    /// The group's faces as a solid; refused when it isn't closed or holds other things.
    fn lone_solid(&mut self, id: Id) -> Result<Vec<csg::Poly>> {
        if self.groups.values().any(|g| g.parent == Some(id)) || self.instances.values().any(|i| i.parent == Some(id)) {
            bail!("{} has other groups or components inside: pick a single solid", csg::name_of(self, id));
        }
        csg::solid_polys(self, id)
    }

    /// Without its holes, those in components too: what exports, renders and other programs take. None when it has none.
    pub fn without_holes(&self) -> Option<Model> {
        if !self.has_holes() {
            return None;
        }
        let mut m = self.clone();
        let gone: Vec<Id> = m.groups.iter().filter(|(_, g)| g.hole).map(|(&k, _)| k).collect();
        // (a locked one goes too: this is a copy)
        let gone = gone.iter().fold(BTreeSet::new(), |mut all, &g| {
            all.extend(m.subtree(g));
            all
        });
        let lost = |g: &Option<Id>| g.is_some_and(|g| gone.contains(&g));
        m.faces.retain(|_, f| !lost(&f.group));
        m.edges.retain(|_, e| !lost(&e.group));
        // (in a damaged file something that stays may use a hole's corner: that corner stays with it)
        let used: BTreeSet<Id> = m.edges.values().flat_map(|e| [e.a, e.b]).chain(m.faces.values().flat_map(|f| f.loops().flatten().copied())).filter(|v| m.vertices.get(v).is_some_and(|v| lost(&v.group))).collect();
        m.vertices.retain(|k, v| !lost(&v.group) || used.contains(k));
        for k in &used {
            m.vertices.get_mut(k).unwrap().group = None;
        }
        m.instances.retain(|_, i| !lost(&i.parent));
        m.groups.retain(|k, _| !gone.contains(k));
        for d in m.definitions.values_mut() {
            if let Some(shown) = d.model.without_holes() {
                d.model = Arc::new(shown);
            }
        }
        Some(m)
    }

    /// The solids a lone hole goes through, among the groups beside it.
    fn solids_under(&mut self, hole: Id) -> Vec<Id> {
        let mut reach: BTreeMap<Id, (DVec3, DVec3)> = BTreeMap::new();
        for v in self.vertices.values() {
            if let Some(g) = v.group {
                let r = reach.entry(g).or_insert((v.p, v.p));
                *r = (r.0.min(v.p), r.1.max(v.p));
            }
        }
        let Some(&(lo, hi)) = reach.get(&hole) else { return Vec::new() };
        let parent = self.groups[&hole].parent;
        let beside: Vec<Id> = self.groups.iter().filter(|(&k, g)| k != hole && !g.hole && !g.locked && g.parent == parent && self.group_visible(Some(k))).map(|(&k, _)| k).collect();
        let near: Vec<Id> = beside
            .into_iter()
            .filter(|&k| {
                reach.get(&k).is_some_and(|&(a, b)| (a + DVec3::splat(1e-6)).cmplt(hi).all() && (lo + DVec3::splat(1e-6)).cmplt(b).all())
            })
            .collect();
        near.into_iter().filter(|&k| self.lone_solid(k).is_ok()).collect()
    }

    /// Join the solids among `ids` and cut the holes out of them, as one group that remembers them all. Only holes
    /// picked: the one solid they go through is found. `roomy`: a person's own call, which may be more detailed than an
    /// agent's.
    pub(crate) fn cut_holes(&mut self, ids: &[Id], name: Option<String>, roomy: bool) -> Result<(Id, usize)> {
        let ids: Vec<Id> = ids.iter().copied().collect::<BTreeSet<Id>>().into_iter().collect();
        if let Some(id) = ids.iter().find(|id| !self.groups.contains_key(id)) {
            bail!("{id} is not a group: only groups can be cut");
        }
        let (holes, mut solids): (Vec<Id>, Vec<Id>) = ids.iter().partition(|id| self.groups[id].hole);
        if holes.is_empty() {
            bail!("none of those is a hole: mark a shape as a hole first");
        }
        if solids.is_empty() {
            let mut found = BTreeSet::new();
            for &h in &holes {
                found.extend(self.solids_under(h));
            }
            match found.len() {
                0 => bail!("the hole doesn't go into a solid: move it into one, then cut"),
                1 => solids.extend(found),
                n => bail!("the hole goes into {n} solids: pick the ones to cut together with it"),
            }
        }
        let all: Vec<Id> = solids.iter().chain(&holes).copied().collect();
        if all.len() > MAX_SHAPES {
            bail!("at most {MAX_SHAPES} shapes at a time");
        }
        self.check_unlocked(&all)?;
        let parent = self.groups[&solids[0]].parent;
        if all.iter().any(|g| self.groups[g].parent != parent) {
            bail!("the shapes must be side by side, not one inside another group");
        }
        let mut parts = Vec::with_capacity(all.len());
        for &id in &all {
            self.check_deadline()?;
            parts.push(self.lone_solid(id)?);
        }
        let shapes = self.remember(&all)?;
        let old = self.groups[&solids[0]].clone();
        let made = self.cut_out(&parts, solids.len(), name.as_deref().unwrap_or(&old.name), roomy)?;
        self.delete(&all)?;
        let g = self.groups.get_mut(&made).unwrap();
        (g.parent, g.tag) = (parent, old.tag);
        g.kept = Some(Kept { shapes: Arc::new(shapes), frame: DMat4::IDENTITY.to_cols_array(), print: 0 });
        let print = self.part_print(made, DMat4::IDENTITY);
        self.groups.get_mut(&made).unwrap().kept.as_mut().unwrap().print = print;
        Ok((made, all.len()))
    }

    /// The first `solids` of `parts` joined, the rest cut out of them, as a new closed group.
    ///
    /// The solid tools take points a few hundredths of a millimetre apart as one, which suits a building and not a part
    /// for a 3D printer: the thin pieces a round cutter makes there fall together and leave gaps. So the work is done
    /// enlarged, and if the result still isn't closed, once more at other sizes, where the pieces fall differently.
    fn cut_out(&mut self, parts: &[Vec<csg::Poly>], solids: usize, name: &str, roomy: bool) -> Result<Id> {
        let (lo, hi) = parts.iter().flatten().flat_map(|p| &p.pts).fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let middle = (lo + hi) / 2.0;
        let fit = (8.0 / (hi - lo).max_element().max(1e-6)).max(1.0);
        // the holes are joined first and cut in one go, which is many times quicker with a lot of them; one after another
        // is for shapes that don't come out closed that way
        let sizes = [fit, fit * 3.7, fit * 0.31, fit * 13.0];
        let joined = sizes.iter().map(|&k| (k, true));
        let single = sizes.iter().map(|&k| (k, false)).filter(|_| parts.len() - solids > 1);
        for (k, together) in joined.chain(single) {
            self.check_deadline()?;
            let sized = |p: &Vec<csg::Poly>| p.iter().filter_map(|p| csg::Poly::new(p.pts.iter().map(|&x| (x - middle) * k).collect(), p.material.clone())).collect::<Vec<_>>();
            let mut whole = sized(&parts[0]);
            for p in &parts[1..solids] {
                whole = csg::boolean_sized(self, whole, sized(p), Op::Union, roomy)?;
            }
            let before = csg::volume(&whole);
            let mut cutters: Vec<Vec<csg::Poly>> = parts[solids..].iter().map(&sized).collect();
            while together && cutters.len() > 1 {
                // in pairs, so that each piece is gone through a few times and not once for every hole
                let mut pairs = std::mem::take(&mut cutters).into_iter();
                while let Some(a) = pairs.next() {
                    cutters.push(match pairs.next() {
                        Some(b) => csg::boolean_sized(self, a, b, Op::Union, roomy)?,
                        None => a,
                    });
                }
            }
            for p in cutters {
                whole = csg::boolean_sized(self, whole, p, Op::Subtract, roomy)?;
            }
            let after = if whole.is_empty() { 0.0 } else { csg::volume(&whole) };
            if after <= before * 1e-9 {
                bail!("nothing would be left: the holes cover the whole solid");
            }
            if before - after <= before * 1e-9 {
                bail!("the holes don't go into the solids picked, so there is nothing to cut");
            }
            let made = csg::to_group(self, &whole, name)?;
            self.straighten(made)?;
            for v in self.vertices.values_mut().filter(|v| v.group == Some(made)) {
                v.p = v.p / k + middle;
            }
            // closed at its real size, and holding what the cut left
            let whole_again = |m: &mut Model| csg::solid_info(m, made).is_some_and(|v| (v * k.powi(3) - after).abs() <= before * 1e-3);
            if whole_again(self) {
                return Ok(made);
            }
            self.delete(&[made])?;
        }
        bail!("the shapes touch in a way that leaves the result open: move one a little and try again")
    }

    /// Take out the points a cut leaves along straight edges: where every face that uses a point runs straight on
    /// through it, it is no corner. They break an edge into many, and thin triangles between them show as lines.
    fn straighten(&mut self, g: Id) -> Result<()> {
        const OFF: f64 = 2e-5; // the solid tools put a point on an edge from this near
        let faces: Vec<Id> = self.faces.iter().filter(|(_, f)| f.group == Some(g)).map(|(&k, _)| k).collect();
        let loops: Vec<Vec<Id>> = faces.iter().flat_map(|k| self.faces[k].loops().cloned()).collect();
        let at = |v: &Id| self.vertices[v].p;
        let on_line = |p: DVec3, a: DVec3, b: DVec3| {
            let d = b - a;
            let t = (p - a).dot(d) / d.length_squared();
            t > 0.0 && t < 1.0 && (a + d * t).distance(p) <= OFF
        };
        // (a corner anywhere is a corner everywhere: the faces along an edge keep the same points)
        let mut corners: BTreeSet<Id> = BTreeSet::new();
        for l in &loops {
            let n = l.len();
            corners.extend((0..n).filter(|&i| !on_line(at(&l[i]), at(&l[(i + n - 1) % n]), at(&l[(i + 1) % n]))).map(|i| l[i]));
        }
        loop {
            self.check_deadline()?;
            // what goes must also be on the whole edge that is left, or a gentle curve would be cut short
            let before = corners.len();
            for l in &loops {
                let kept: Vec<usize> = (0..l.len()).filter(|&i| corners.contains(&l[i])).collect();
                if kept.len() < 3 {
                    corners.extend(l);
                    continue;
                }
                for (j, &from) in kept.iter().enumerate() {
                    let to = kept[(j + 1) % kept.len()];
                    let mut i = (from + 1) % l.len();
                    while i != to {
                        if !on_line(at(&l[i]), at(&l[from]), at(&l[to])) {
                            corners.insert(l[i]);
                        }
                        i = (i + 1) % l.len();
                    }
                }
            }
            if corners.len() == before {
                break;
            }
        }
        let gone: BTreeSet<Id> = loops.iter().flatten().copied().filter(|v| !corners.contains(v)).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let pair = |a: Id, b: Id| (a.min(b), a.max(b));
        let mut old: BTreeMap<(Id, Id), Edge> = BTreeMap::new();
        self.edges.retain(|_, e| {
            let goes = gone.contains(&e.a) || gone.contains(&e.b);
            if goes {
                old.insert(pair(e.a, e.b), e.clone());
            }
            !goes
        });
        let mut made: BTreeSet<(Id, Id)> = BTreeSet::new();
        for l in &loops {
            let n = l.len();
            for i in (0..n).filter(|&i| corners.contains(&l[i]) && !corners.contains(&l[(i + 1) % n])) {
                let end = (1..=n).map(|j| l[(i + j) % n]).find(|v| corners.contains(v)).unwrap_or(l[i]);
                if let Some(e) = old.get(&pair(l[i], l[(i + 1) % n])).filter(|_| made.insert(pair(l[i], end))) {
                    let id = self.new_id();
                    self.edges.insert(id, Edge { a: l[i], b: end, ..e.clone() });
                }
            }
        }
        for k in &faces {
            let f = self.faces.get_mut(k).unwrap();
            f.outer.retain(|v| corners.contains(v));
            f.holes.iter_mut().for_each(|h| h.retain(|v| corners.contains(v)));
        }
        self.vertices.retain(|k, _| !gone.contains(k));
        Ok(())
    }

    fn remember(&self, ids: &[Id]) -> Result<Shapes> {
        let place: BTreeMap<Id, Id> = ids.iter().enumerate().map(|(i, &g)| (g, i as Id)).collect();
        let at = |g: &Option<Id>| g.and_then(|g| place.get(&g).copied());
        let mut out = Shapes::default();
        let mut points: BTreeMap<Id, Id> = BTreeMap::new();
        for (&k, v) in &self.vertices {
            if let Some(g) = at(&v.group) {
                points.insert(k, out.points.len() as Id);
                out.points.push((v.p.to_array(), g));
            }
        }
        // (only a damaged file has a shape using another one's corner)
        let point = |v: &Id| points.get(v).copied().ok_or_else(|| anyhow::anyhow!("one of the shapes shares corners with something else: explode it and group it again, then cut"));
        let on = |l: &[Id]| l.iter().map(point).collect::<Result<Vec<Id>>>();
        for e in self.edges.values() {
            if let Some(g) = at(&e.group) {
                out.edges.push(Edge { a: point(&e.a)?, b: point(&e.b)?, group: Some(g), ..e.clone() });
            }
        }
        for f in self.faces.values() {
            if let Some(g) = at(&f.group) {
                for n in f.material.iter().chain(&f.back_material) {
                    if let Some(m) = self.find_material(n) {
                        out.colors.insert(n.clone(), m.color);
                    }
                }
                out.faces.push(Face { outer: on(&f.outer)?, holes: f.holes.iter().map(|h| on(h)).collect::<Result<_>>()?, group: Some(g), ..f.clone() });
            }
        }
        for id in ids {
            let mut g = Group { parent: None, locked: false, ..self.groups[id].clone() };
            if g.kept.as_ref().is_some_and(|k| k.depth() >= MAX_NESTED) {
                g.kept = None; // cut again and again: the oldest steps are let go
            }
            out.groups.push(g);
        }
        let count = out.points.len() + out.edges.len() + out.faces.len() + out.groups.iter().filter_map(|g| g.kept.as_ref()).map(Kept::count).sum::<usize>();
        if count > MAX_KEPT {
            bail!("these shapes are too detailed to cut this way ({count} points, edges and faces; the most is {MAX_KEPT}): use Subtract");
        }
        Ok(out)
    }

    /// Has a cut group been reshaped by hand since (so its shapes no longer make it)?
    pub(crate) fn cut_edited(&self, g: Id) -> bool {
        self.groups.get(&g).and_then(|x| x.kept.as_ref()).is_some_and(|k| self.part_print(g, DMat4::from_cols_array(&k.frame)) != k.print)
    }

    /// Take a cut group apart into the shapes it was made of, where it now stands. None: it remembers none, or it has
    /// been reshaped by hand since, which giving the shapes back would undo.
    pub(crate) fn take_apart(&mut self, gid: Id) -> Result<Option<Vec<Id>>> {
        let Some(kept) = self.groups.get(&gid).and_then(|g| g.kept.clone()) else { return Ok(None) };
        if self.cut_edited(gid) {
            return Ok(None);
        }
        let t = DMat4::from_cols_array(&kept.frame);
        let s = &kept.shapes;
        self.check_room(s.points.len() + s.edges.len() + s.faces.len())?;
        let up = self.groups[&gid].parent;
        // anything put into the group since stays, a level up
        for g in self.groups.values_mut().filter(|g| g.parent == Some(gid)) {
            g.parent = up;
        }
        for i in self.instances.values_mut().filter(|i| i.parent == Some(gid)) {
            i.parent = up;
        }
        let inside = |g: &Option<Id>| *g == Some(gid);
        self.faces.retain(|_, f| !inside(&f.group));
        self.edges.retain(|_, e| !inside(&e.group));
        self.vertices.retain(|_, v| !inside(&v.group));
        self.groups.remove(&gid);
        if self.active_group == Some(gid) {
            self.active_group = up;
        }
        let groups: Vec<Id> = s.groups.iter().map(|_| self.new_id()).collect();
        for (&id, g) in groups.iter().zip(&s.groups) {
            self.groups.insert(id, Group { parent: up, ..g.clone() });
        }
        let on = |g: &Option<Id>| g.map(|g| groups[g as usize]);
        let mut points = Vec::with_capacity(s.points.len());
        for (p, g) in &s.points {
            let id = self.new_id();
            self.vertices.insert(id, Vertex { p: t.transform_point3(DVec3::from(*p)), group: Some(groups[*g as usize]) });
            points.push(id);
        }
        let mut curves: BTreeMap<Id, Id> = BTreeMap::new();
        for e in &s.edges {
            let curve = e.curve.map(|c| *curves.entry(c).or_insert_with(|| self.new_id()));
            let id = self.new_id();
            self.edges.insert(id, Edge { a: points[e.a as usize], b: points[e.b as usize], group: on(&e.group), curve, ..e.clone() });
        }
        for (name, &color) in &s.colors {
            if self.find_material(name).is_none() {
                self.materials.insert(name.clone(), Material { color, opacity: 1.0, ..Default::default() });
            }
        }
        let mirrored = t.determinant() < 0.0;
        let mut look = Lookup::default();
        for f in &s.faces {
            self.check_deadline()?;
            let ring = |l: &Vec<Id>| l.iter().map(|&v| points[v as usize]).collect::<Vec<Id>>();
            let mut f = Face { outer: ring(&f.outer), holes: f.holes.iter().map(ring).collect(), group: on(&f.group), ..f.clone() };
            if mirrored {
                f.reverse();
            }
            self.insert_face_with(f, &mut look);
        }
        // their own sizes, axes and shapes went along with it
        let set: BTreeSet<Id> = groups.iter().copied().collect();
        self.follow_recipes(&set, t);
        for g in &groups {
            if let Some(g) = self.groups.get_mut(g) {
                g.axes = g.axes.and_then(|a| crate::model::axes_through(t, a));
            }
        }
        Ok(Some(groups))
    }
}
