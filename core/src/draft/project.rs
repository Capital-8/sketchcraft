//! Viewport to display list: a plan (the model's cut, drawn as vector fills), or an elevation,
//! section or parallel 3D view (vector line work with the hidden lines removed, see `hidden`), or
//! a picture for a perspective or unscaled view. Dimensions and the callouts' placement live here too.

use super::hidden::{Proj, View};
use super::ir::*;
use super::paper::{scale_label, scale_of};
use crate::layout::{dims_on_floor, plan_extras, swing_arc, PlanExtras, ViewportSpec};
use crate::model::Model;
use crate::render::{self, CameraSpec, RenderOpts};
use anyhow::{bail, Result};
use glam::DVec3;

// ---- plans -----------------------------------------------------------------------------

/// Where a plan's content lies (meters): the cut, its dimension strings and callouts.
/// `same`: the plan's own cut, when `bm` is the model itself (no environment to leave out), so it isn't cut twice.
fn plan_points(bm: &Model, v: &ViewportSpec, z: f64, same: Option<&crate::section::Cut>) -> Result<(Vec<(f64, f64)>, PlanExtras, f64)> {
    let own;
    let cut = match same {
        Some(c) => c,
        None => {
            own = bm.section(DVec3::new(0.0, 0.0, z), DVec3::new(0.0, 0.0, -1.0))?;
            &own
        }
    };
    let floor = v.floor.unwrap_or(z - 1.22);
    let mut pts: Vec<(f64, f64)> = cut.segments.iter().flat_map(|(a, b)| [(a.x, a.y), (b.x, b.y)]).collect();
    if pts.is_empty() {
        // nothing stands here: a CAD drawing lying on the floor is the plan
        let groups = bm.drawing_groups();
        if !groups.is_empty() {
            pts.extend(bm.world_edges().iter().filter(|e| on_drawing(bm, &groups, e, floor)).flat_map(|e| [(e.a.x, e.a.y), (e.b.x, e.b.y)]));
        }
    }
    // dimension strings on this floor count toward the plan's size
    pts.extend(dims_on_floor(bm, floor));
    let mut extras = if v.callouts { plan_extras(bm, floor, z, !v.marks.is_empty()) } else { PlanExtras::default() };
    if v.no_auto_dims {
        // the sheet has attached dimensions (`dimension_auto`) in their place
        extras.dims.clear();
    }
    pts.extend(extras.reach.iter().copied());
    Ok((pts, extras, floor))
}

/// Is `e` a line of a CAD drawing (one of `groups`) that lies on the floor of a plan?
fn on_drawing(m: &Model, groups: &std::collections::HashSet<crate::model::Id>, e: &crate::components::WEdge, floor: f64) -> bool {
    let flat = |z: f64| z > floor - 0.02 && z < floor + 0.05;
    if groups.is_empty() || e.soft || !flat(e.a.z) || !flat(e.b.z) {
        return false;
    }
    let group = match e.path.first() {
        Some(i) => m.instances.get(i).and_then(|i| i.parent),
        None => m.edges.get(&e.owner).and_then(|e| e.group),
    };
    group.is_some_and(|g| groups.contains(&g))
}

/// A floor plan viewport: the section at height `z` as vector paths, to scale (or fitted).
/// Returns its caption and the scale denominator.
pub(super) fn plan(cv: &mut Cv, m: &Model, bm: &Model, v: &ViewportSpec, z: f64, pens: &Pens) -> Result<(String, Option<f64>)> {
    let sh = cv.h_mm;
    let y = |mm: f64| (sh - mm) * PT;
    let cut = pens.section(m, DVec3::new(0.0, 0.0, z), DVec3::new(0.0, 0.0, -1.0))?;
    let (pts, extras, floor) = plan_points(bm, v, z, std::ptr::eq(m, bm).then_some(&cut))?;
    if pts.is_empty() {
        bail!("nothing is cut at {z} m");
    }
    let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.0), hi.max(p.0)));
    let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
    // meters -> mm on paper
    let denom = match &v.scale {
        Some(s) => scale_of(s)?,
        None => ((x1 - x0) * 1000.0 / (v.w * 0.9)).max((y1 - y0) * 1000.0 / (v.h * 0.9)),
    };
    let k = 1000.0 / denom;
    let (cx, cy) = (v.x + v.w / 2.0, v.y + v.h / 2.0);
    // the drawing stays where it was made: pinned to its anchor, or (when it has none yet) the middle
    // of the building
    let (mx, my) = v.anchor.map(|a| (a[0], a[1])).unwrap_or(((x0 + x1) / 2.0, (y0 + y1) / 2.0));
    // plan +Y is up the sheet
    let to = |px: f64, py: f64| -> (f64, f64) { ((cx + (px - mx) * k) * PT, y(cy - (py - my) * k)) };
    let units = if m.units.is_empty() { "m" } else { m.units.as_str() };
    let drawing = m.drawing_groups();
    cv.clipped(v.x * PT, y(v.y + v.h), v.w * PT, v.h * PT, |cv| {
        // a CAD drawing lying on this floor, under everything built on it
        if !drawing.is_empty() {
            let base = pens.ink(pens.thin);
            pens.with_edges(m, |edges| for e in edges.iter().filter(|e| on_drawing(m, &drawing, e, floor)) {
                let pen = pens.for_tag(&m.drafting, e.tag.as_deref(), e.draft.as_deref(), base.clone(), false);
                cv.line(to(e.a.x, e.a.y), to(e.b.x, e.b.y), &pen);
            });
        }
        // cut walls: solid dark on paper; pale with white outlines on a blueprint; holes left open (even-odd);
        // a tag's cut style fills its regions its own way (`cut_region`)
        for r in &cut.regions {
            let rings: Vec<Vec<[f64; 2]>> = std::iter::once(&r.outer)
                .chain(r.holes.iter())
                .map(|ring| {
                    ring.iter()
                        .map(|p| {
                            let (a, b) = to(p.x, p.y);
                            [a / PT, sh - b / PT]
                        })
                        .collect()
                })
                .collect();
            cut_region(cv, m, r.tag.as_deref(), rings, sh, denom, pens);
        }
        // everything else the cut passes through (glass, frames): thin lines
        let thin = pens.ink(pens.thin);
        for (a, b) in &cut.segments {
            cv.line(to(a.x, a.y), to(b.x, b.y), &thin);
        }
        // what's below the cut on this floor, seen from above: stair treads, counters, fixtures
        // (finer and lighter than the cut)
        let faint = Pen::new(pens.hair, pens.faint());
        pens.with_edges(m, |edges| for e in edges.iter().filter(|e| !e.soft) {
            let (lo, hi) = (e.a.z.min(e.b.z), e.a.z.max(e.b.z));
            if lo < floor + 0.02 && hi < floor + 0.02 {
                continue; // lying on the floor: the floor's own outline, not a thing on it
            }
            if on_drawing(m, &drawing, e, floor) {
                continue; // drawn already, underneath
            }
            if lo < floor - 0.01 || hi > z + 1e-3 {
                continue;
            }
            if (e.a.x - e.b.x).hypot(e.a.y - e.b.y) < 0.01 {
                continue; // vertical: a point from above
            }
            let pen = if e.tag.is_some() || e.draft.is_some() { pens.for_tag(&m.drafting, e.tag.as_deref(), e.draft.as_deref(), faint.clone(), false) } else { faint.clone() };
            cv.line(to(e.a.x, e.a.y), to(e.b.x, e.b.y), &pen);
        });
        stairs(cv, m, pens, floor, &to);
        overhead(cv, m, pens, floor, z, &to);
        annotations(cv, m, pens, floor, units, &to);
        // worked-out callouts: exterior dimension chains, door/window tags, elevation markers, north arrow;
        // short neighbours take turns lifting their labels
        let mut lift = false;
        for (a, b, off) in &extras.dims {
            let short = a.distance(*b) * 1000.0 / denom < 12.0;
            lift = short && !lift;
            dimension_lift(cv, pens, *a, *b, *off, &to, units, lift);
        }
        for (p, label, kind) in &extras.tags {
            let (tx, ty) = to(p.x, p.y);
            crate::callouts::tag(cv, pens, tx, ty, label, *kind);
        }
        if let (Some((p, _)), 4) = (extras.marks.first(), v.marks.len()) {
            let (mx, my) = to(p.x, p.y);
            crate::callouts::elevation_key(cv, pens, mx, my, &v.marks);
        }
        if let Some(sm) = &v.section_mark {
            let (o, look) = (DVec3::from(sm.origin), DVec3::new(sm.look[0], sm.look[1], 0.0).normalize_or_zero());
            // the line runs across the plan, past the building on both sides and every dimension and tag around it
            let along = DVec3::Z.cross(look);
            let reach: Vec<f64> = pts.iter().map(|(px, py)| (DVec3::new(*px, *py, 0.0) - DVec3::new(o.x, o.y, 0.0)).dot(along)).collect();
            let (s0, s1) = reach.iter().fold((f64::MAX, f64::MIN), |(a, b), s| (a.min(*s), b.max(*s)));
            if s0 < s1 {
                let (a, b) = (o + along * (s0 - 0.7), o + along * (s1 + 0.7));
                // kept inside the frame (between the dimensions and its edge)
                let inside = |p: (f64, f64)| ((p.0).clamp(v.x * PT + 14.0, (v.x + v.w) * PT - 14.0), (p.1).clamp(y(v.y + v.h) + 14.0, y(v.y) - 14.0));
                let (pa, pb) = (inside(to(a.x, a.y)), inside(to(b.x, b.y)));
                cv.line(pa, pb, &pens.ink(pens.heavy).dashed(&[9.0 / PT, 2.0 / PT, 2.0 / PT, 2.0 / PT]));
                // heads at both ends: which way it looks, and where it's drawn
                let lp = {
                    let q = to(o.x + look.x, o.y + look.y);
                    let p0 = to(o.x, o.y);
                    let (dx, dy) = (q.0 - p0.0, q.1 - p0.1);
                    let l = dx.hypot(dy).max(1e-9);
                    (dx / l, dy / l)
                };
                let (num, sheet) = sm.label.split_once('/').unwrap_or((sm.label.as_str(), ""));
                for p in [pa, pb] {
                    crate::callouts::elevation_marker(cv, pens, p.0, p.1, lp, num, sheet);
                }
            }
        }
        if v.callouts {
            crate::callouts::north_arrow(cv, pens, (v.x + v.w - 9.0) * PT, y(v.y + v.h - 11.0));
        }
    });
    let label = v.label.clone().unwrap_or_else(|| format!("Plan at {z:.2} m"));
    let label = match &v.scale {
        Some(s) => format!("{label}   {}", scale_label(s, denom)),
        None => label,
    };
    Ok((label, Some(denom)))
}

/// One cut region (paper mm, y down; the outer ring, then its holes) of a plan or section at 1:`denom`, filled as its
/// tag's cut style says (`TagStyle.cut`, design §3.4): the drawing's solid poché (no style), a solid colour, the
/// paper colour with the tag's hatch over it, or the paper colour alone (`None`: a blank cut that still hides what is
/// beyond it). Always with the cut outline on top, in the tag's outline pen (`Pens::for_cut`).
fn cut_region(cv: &mut Cv, m: &Model, tag: Option<&str>, rings: Vec<Vec<[f64; 2]>>, sh: f64, denom: f64, pens: &Pens) {
    use crate::drafting::CutFill;
    let mut segs = Vec::new();
    for ring in &rings {
        for (i, q) in ring.iter().enumerate() {
            segs.push(if i == 0 { Seg::M(*q) } else { Seg::L(*q) });
        }
        segs.push(Seg::Z);
    }
    let d = &m.drafting;
    let outline = pens.for_cut(d, tag);
    let fill = |rgb| Some(Fill { rgb, even_odd: true });
    match (d.cut_fill(tag), d.cut_hatch(tag)) {
        (CutFill::Hatch, Some(u)) => {
            cv.push(Prim::Path(PathPrim { segs: segs.clone(), pen: None, fill: fill(pens.paper), prov: None }));
            cv.push(Prim::Hatch(super::cache::hatch_on_sheet(d, u, rings, sh, denom, pens)));
            cv.push(Prim::Path(PathPrim { segs, pen: Some(outline), fill: None, prov: None }));
        }
        (CutFill::None, _) => cv.push(Prim::Path(PathPrim { segs, pen: Some(outline), fill: fill(pens.paper), prov: None })),
        (CutFill::Solid, _) => {
            let own = tag.and_then(|t| d.tag_style(t)).and_then(|t| super::ir::parse_hex(&t.cut.color));
            cv.push(Prim::Path(PathPrim { segs, pen: Some(outline), fill: fill(own.unwrap_or(pens.cut_fill)), prov: None }))
        }
        _ => cv.push(Prim::Path(PathPrim { segs, pen: Some(outline), fill: fill(pens.cut_fill), prov: None })),
    }
}

/// Stairs: on the floor they start from, the treads up to the cut with UP; on the floor they arrive
/// at, the whole run seen through the opening with DN.
fn stairs(cv: &mut Cv, m: &Model, pens: &Pens, floor: f64, to: &dyn Fn(f64, f64) -> (f64, f64)) {
    let ink = pens.ink;
    for (gid, g) in &m.groups {
        crate::deadline::poll();
        if !g.name.to_ascii_lowercase().contains("stair") || g.name.to_ascii_lowercase().contains("rail") {
            continue;
        }
        let es: Vec<(DVec3, DVec3)> = m.edges.values().filter(|e| e.group == Some(*gid) && !e.soft).map(|e| (m.p(e.a), m.p(e.b))).collect();
        let Some(first) = es.first() else { continue };
        let (mut lo, mut hi) = (first.0, first.0);
        for (a, b) in &es {
            crate::deadline::poll();
            lo = lo.min(*a).min(*b);
            hi = hi.max(*a).max(*b);
        }
        let starts_here = (lo.z - floor).abs() < 0.3;
        let arrives_here = (hi.z - floor).abs() < 0.3 && !starts_here;
        if !starts_here && !arrives_here {
            continue;
        }
        if arrives_here {
            // the run below, through the floor opening
            let hair = pens.ink(pens.hair);
            for (a, b) in &es {
                if (a.x - b.x).hypot(a.y - b.y) < 0.01 {
                    continue;
                }
                cv.line(to(a.x, a.y), to(b.x, b.y), &hair);
            }
        }
        // which way it climbs: toward the side its high treads are on
        let long_x = hi.x - lo.x > hi.y - lo.y;
        let mid_lo = |p: DVec3| if long_x { p.x < (lo.x + hi.x) / 2.0 } else { p.y < (lo.y + hi.y) / 2.0 };
        let (mut zl, mut nl, mut zh, mut nh) = (0.0, 0, 0.0, 0);
        for (a, b) in &es {
            for p in [a, b] {
                if mid_lo(*p) {
                    zl += p.z;
                    nl += 1;
                } else {
                    zh += p.z;
                    nh += 1;
                }
            }
        }
        let climbs_up = zh / nh.max(1) as f64 >= zl / nl.max(1) as f64;
        let (cx, cy) = ((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
        let half = if long_x { (hi.x - lo.x) * 0.35 } else { (hi.y - lo.y) * 0.35 };
        let (sx, sy, ex, ey) = if long_x { (cx - half, cy, cx + half, cy) } else { (cx, cy - half, cx, cy + half) };
        // arrow points up the stair (UP) or down it (DN)
        let ((ax, ay), (bx, by)) = if climbs_up == starts_here { ((sx, sy), (ex, ey)) } else { ((ex, ey), (sx, sy)) };
        let (p, q) = (to(ax, ay), to(bx, by));
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let l = dx.hypot(dy).max(1e-6);
        let (ux, uy) = (dx / l * 5.0, dy / l * 5.0);
        cv.line(p, q, &pens.ink(pens.medium));
        cv.path(&[q, (q.0 - ux - uy * 0.5, q.1 - uy + ux * 0.5), (q.0 - ux + uy * 0.5, q.1 - uy - ux * 0.5)], true, None, Some(Fill { rgb: ink, even_odd: false }));
        cv.text(p.0 + 3.0, p.1 - 8.0, if starts_here { "UP" } else { "DN" }, 6.0, true, ink, 0.0);
    }
}

/// Overhead: shelves, closets and upper cabinets above the cut, dashed.
fn overhead(cv: &mut Cv, m: &Model, pens: &Pens, floor: f64, z: f64, to: &dyn Fn(f64, f64) -> (f64, f64)) {
    let pen = pens.ink(pens.thin).dashed(&[2.0 / PT, 1.5 / PT]);
    for (gid, g) in &m.groups {
        crate::deadline::poll();
        let n = g.name.to_ascii_lowercase();
        let furniture = matches!(m.classes.get(gid).map(|s| s.as_str()), Some("IfcFurniture") | Some("IfcCovering"));
        if !(furniture || ["shelf", "closet", "cabinet", "upper"].iter().any(|w| n.contains(w))) {
            continue;
        }
        for e in m.edges.values().filter(|e| e.group == Some(*gid) && !e.soft) {
            crate::deadline::poll();
            let (a, b) = (m.p(e.a), m.p(e.b));
            if a.z.min(b.z) <= z || a.z.max(b.z) > floor + 2.8 || (a.x - b.x).hypot(a.y - b.y) < 0.01 {
                continue;
            }
            cv.line(to(a.x, a.y), to(b.x, b.y), &pen);
        }
    }
}

/// Notes and dimensions placed on this floor (room names, overall sizes, door swings).
fn annotations(cv: &mut Cv, m: &Model, pens: &Pens, floor: f64, units: &str, to: &dyn Fn(f64, f64) -> (f64, f64)) {
    let ink = pens.ink;
    let on_floor = |pz: f64| pz > floor - 0.05 && pz < floor + 1.0;
    for a in &m.annotations {
        match a {
            // text that lies on the floor: at its own size and angle, as it was drawn
            crate::model::Annotation::Text { at, text, leader, flat: Some(f), .. } if on_floor(at.z) && f.along.cross(f.up).z > 0.9 => {
                let (px, py) = to(at.x, at.y);
                if let Some(l) = leader {
                    cv.line((px, py), to(l.x, l.y), &pens.ink(pens.thin));
                }
                let top = *at + f.up * f.height;
                let (tx, ty) = to(top.x, top.y);
                let size = (tx - px).hypot(ty - py) / super::font::CAPITAL;
                if size < 0.5 {
                    continue; // a speck at this scale
                }
                let ahead = *at + f.along;
                let (ax, ay) = to(ahead.x, ahead.y);
                let lines: Vec<&str> = text.lines().collect();
                for (i, line) in lines.iter().enumerate() {
                    let start = f.line_start(*at, i, lines.len(), super::font::width(line, f.height / super::font::CAPITAL, false));
                    let (x, y) = to(start.x, start.y);
                    cv.text(x, y, line, size, false, ink, (ay - py).atan2(ax - px));
                }
            }
            crate::model::Annotation::Text { at, text, leader, .. } if on_floor(at.z) => {
                // centered, line by line
                let lines: Vec<&str> = text.lines().collect();
                let (px, py) = to(at.x, at.y);
                // a leader: from the edge of the note to a dot on what it's about
                if let Some(l) = leader {
                    let (lx, ly) = to(l.x, l.y);
                    let (dx, dy) = (lx - px, ly - py);
                    let d = dx.hypot(dy);
                    if d > 4.0 {
                        let w = lines.iter().map(|s| crate::callouts::text_w(s, 7.0)).fold(0.0, f64::max) / 2.0 + 3.0;
                        let h = lines.len() as f64 * 4.5 + 3.0;
                        // leave the text box where the line crosses it
                        let t = (w / dx.abs().max(1e-6)).min(h / dy.abs().max(1e-6)).min(0.9);
                        cv.line((px + dx * t, py + dy * t), (lx, ly), &pens.ink(pens.thin));
                        cv.circle(lx, ly, 1.3, None, Some(ink));
                    }
                }
                for (i, line) in lines.iter().enumerate() {
                    let size = if i == 0 { 7.0 } else { 5.5 };
                    let w = super::font::width(line, size, i == 0);
                    let yy = py + (lines.len() as f64 / 2.0 - i as f64 - 0.8) * 8.0;
                    cv.text(px - w / 2.0, yy, line, size, i == 0, ink, 0.0);
                }
            }
            crate::model::Annotation::Swing { hinge, from, to: open, .. } if on_floor(hinge.z) => {
                let (h, o) = (to(hinge.x, hinge.y), to(open.x, open.y));
                cv.line(h, o, &pens.ink(pens.medium));
                let arc: Vec<(f64, f64)> = swing_arc(*hinge, *from, *open, 16).iter().map(|p| to(p.x, p.y)).collect();
                cv.pline(&arc, false, &pens.ink(pens.hair));
            }
            crate::model::Annotation::Dimension { a: da, b: db, offset, .. } if on_floor(da.z) && on_floor(db.z) => {
                dimension_lift(cv, pens, *da, *db, *offset, to, units, false);
            }
            _ => {}
        }
    }
}

/// A dimension: the line `offset` out from a-b, extension lines, ticks and the length along it.
/// `lift`: a short segment whose text sits a line further out (so neighbouring short ones don't collide).
#[allow(clippy::too_many_arguments)]
pub fn dimension_lift(cv: &mut Cv, pens: &Pens, da: DVec3, db: DVec3, offset: DVec3, to: &dyn Fn(f64, f64) -> (f64, f64), units: &str, lift: bool) {
    let (pa, pb) = (da + offset, db + offset);
    let (p, q) = (to(pa.x, pa.y), to(pb.x, pb.y));
    let (o1, o2) = (to(da.x, da.y), to(db.x, db.y));
    cv.line(p, q, &pens.ink(pens.thin));
    // extension lines and tick marks
    for (from, at) in [(o1, p), (o2, q)] {
        let (dx, dy) = (at.0 - from.0, at.1 - from.1);
        let l = dx.hypot(dy).max(1e-6);
        let gap = 2.0f64.min(l * 0.3);
        cv.line((from.0 + dx / l * gap, from.1 + dy / l * gap), (at.0 + dx / l * 2.0, at.1 + dy / l * 2.0), &pens.ink(pens.hair));
        cv.line((at.0 - 2.5, at.1 - 2.5), (at.0 + 2.5, at.1 + 2.5), &pens.ink(pens.medium));
    }
    let label = crate::units::format(da.distance(db), units);
    let (mx, my) = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
    let ang = (q.1 - p.1).atan2(q.0 - p.0);
    let ang = if !(-std::f64::consts::FRAC_PI_2..=std::f64::consts::FRAC_PI_2).contains(&ang) { ang + std::f64::consts::PI } else { ang };
    let (ca, sa) = (ang.cos(), ang.sin());
    let w = crate::callouts::text_w(&label, 6.0);
    // text along the line, on the side away from the building; a short segment's text can be lifted
    // a line further out
    let (ox, oy) = {
        let (a, b) = (to(0.0, 0.0), to(offset.x, offset.y));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = dx.hypot(dy).max(1e-9);
        (dx / l, dy / l)
    };
    // the text's "up" (-sa, ca) points outward, or flip which side it hangs on
    let up = if -sa * ox + ca * oy >= 0.0 { 1.0 } else { -1.0 };
    let len = (q.0 - p.0).hypot(q.1 - p.1);
    let raise = if lift && w > len - 3.0 { 7.0 } else { 0.0 };
    let base = if up > 0.0 { 2.0 + raise } else { -6.5 - raise };
    let (tx, ty) = (mx - ca * w / 2.0 - sa * base, my - sa * w / 2.0 + ca * base);
    cv.text(tx, ty, &label, 6.0, false, pens.ink, ang);
}

// ---- elevations, sections, 3D views ---------------------------------------------------------

/// The standard views a name can ask for (anything else must be a saved view's name).
const STANDARD_VIEWS: [&str; 6] = ["iso", "top", "front", "back", "left", "right"];

/// The way a named standard view looks (from outside, in), as the picture views have always had it.
fn standard_look(name: &str) -> DVec3 {
    let eye = match name {
        "front" => DVec3::new(0.0, -1.0, 0.12),
        "back" => DVec3::new(0.0, 1.0, 0.12),
        "left" => DVec3::new(-1.0, 0.0, 0.12),
        "right" => DVec3::new(1.0, 0.0, 0.12),
        "top" => DVec3::new(0.0, -0.001, 1.0),
        _ => DVec3::new(1.0, -1.35, 0.95),
    };
    -eye.normalize()
}

/// A section viewport's plane: its origin and the way it looks (from the far side of the plane).
pub(crate) fn section_of(v: &ViewportSpec) -> Option<(DVec3, DVec3)> {
    v.section.map(|s| (DVec3::new(s[0], s[1], s[2]), DVec3::new(s[3], s[4], 0.0).normalize_or_zero()))
}

/// The section cut of the scene a 3D viewport follows: the plane through the origin, keeping the side the normal
/// points to (#769). Not a building section: it changes nothing about where the view looks from.
pub(crate) fn clip_of(v: &ViewportSpec) -> Option<(DVec3, DVec3)> {
    v.clip.map(|c| (DVec3::new(c[0], c[1], c[2]), DVec3::new(c[3], c[4], c[5]).normalize_or_zero())).filter(|(_, n)| n.length_squared() > 0.5)
}

/// Where a true elevation (or a section) is seen from: the way from the model toward the viewer.
pub(crate) fn elev_dir_of(v: &ViewportSpec) -> Option<DVec3> {
    if let Some((_, look)) = section_of(v) {
        return Some(-look);
    }
    // a true elevation: looking dead level at the side, from the middle
    match v.view.as_str() {
        "front" => Some(DVec3::new(0.0, -1.0, 0.0)),
        "back" => Some(DVec3::new(0.0, 1.0, 0.0)),
        "left" => Some(DVec3::new(-1.0, 0.0, 0.0)),
        "right" => Some(DVec3::new(1.0, 0.0, 0.0)),
        _ => None,
    }
    .filter(|_| v.callouts && v.scale.is_some())
}

/// The way a scaled view looks, the point it is pinned to when it has no anchor (`center`: the middle of the
/// building), and whether a saved view looked up by name decides it (so a change to the saved views can move it).
pub(crate) fn look_of(m: &Model, v: &ViewportSpec, center: DVec3) -> (DVec3, DVec3, bool) {
    if let Some((_, look)) = section_of(v) {
        return (look, center, false);
    }
    if let Some(c) = &v.camera {
        // a saved sheet's viewport with a camera of its own
        return (DVec3::from(c.target) - DVec3::from(c.eye), DVec3::from(c.target), false);
    }
    if let Some(s) = m.views.iter().find(|s| s.name == v.view) {
        return (DVec3::from(s.target) - DVec3::from(s.eye), DVec3::from(s.target), true);
    }
    match elev_dir_of(v) {
        Some(dir) => (-dir, center, true),
        None => (standard_look(&v.view), center, true),
    }
}

pub(super) fn view(cv: &mut Cv, m: &Model, bm: &Model, v: &ViewportSpec, pens: &Pens) -> Result<(String, Option<f64>)> {
    let sh = cv.h_mm;
    let y = |mm: f64| (sh - mm) * PT;
    let mut label = v.label.clone().unwrap_or_else(|| v.view.clone());
    let (sec, elev_dir) = (section_of(v), elev_dir_of(v));
    let bounds = bm.world_bounds();
    let denom = match &v.scale {
        Some(s) => Some(scale_of(s)?),
        None => None,
    };
    if let (Some(s), Some(d)) = (&v.scale, denom) {
        label = format!("{label}   {}", scale_label(s, d));
    }
    // a perspective or unscaled view is a picture
    let Some(d) = denom.filter(|_| !v.raster) else {
        raster(cv, m, v, pens, sec, bounds, elev_dir);
        return Ok((label, denom));
    };
    let center = bounds.map(|(lo, hi)| (lo + hi) / 2.0).unwrap_or(DVec3::ZERO);
    let (look, auto_anchor, _) = look_of(m, v, center);
    if look.length_squared() < 1e-12 {
        bail!("the view \"{}\" looks at nothing", v.view);
    }
    let anchor = v.anchor.map(DVec3::from).unwrap_or(auto_anchor);
    let k = 1000.0 / d;
    let proj = Proj::new(anchor, look, k, [v.x + v.w / 2.0, v.y + v.h / 2.0]);
    let rect = [v.x, v.y, v.w, v.h];
    let hv = View { m, proj: proj.clone(), rect, clip: sec.or_else(|| clip_of(v)), beyond: v.beyond, pens, inject_panic: false, cover: true };
    let lines = hv.lines()?;
    let art = if v.page_art && !pens.blueprint { page_art(m, &proj, rect, &pens.art) } else { Vec::new() };
    cv.clipped(v.x * PT, y(v.y + v.h), v.w * PT, v.h * PT, |cv| {
        cv.out.extend(art);
        cv.out.extend(lines);
        // a section — a building section, or the section cut a scene carries (#811) — gets its sliced faces filled
        // solid over the picture, with the cut outline on top, so a section scene reads like a section, not a hole
        if let Some((origin, look)) = sec.or_else(|| clip_of(v)) {
            if let Ok(cut) = pens.section(m, origin, look) {
                // the cut is drawn in the same frame as the lines
                let to = |p: DVec3| proj.xy(p);
                for r in &cut.regions {
                    let rings: Vec<Vec<[f64; 2]>> = std::iter::once(&r.outer).chain(r.holes.iter()).map(|ring| ring.iter().map(|p| to(*p)).collect()).collect();
                    cut_region(cv, m, r.tag.as_deref(), rings, sh, d, pens);
                }
                let thin = pens.ink(pens.thin);
                for (a, b) in &cut.segments {
                    cv.push(Prim::Path(PathPrim { segs: vec![Seg::M(to(*a)), Seg::L(to(*b))], pen: Some(thin.clone()), fill: None, prov: None }));
                }
            }
        }
        // level datums across a true elevation
        if let (Some(_), Some((lo, hi))) = (elev_dir, bounds) {
            if !v.levels.is_empty() {
                let units = if m.units.is_empty() { "m" } else { m.units.as_str() };
                let base = v.levels.first().map(|l| l.1).unwrap_or(0.0);
                // the datum lines run the width of the building, or (pinned drawings) the whole frame, so
                // what's elsewhere in the model can't change them
                let (smin, smax) = if v.anchor.is_some() {
                    let half = v.w / 2.0 / k;
                    (-half, half)
                } else {
                    // screen right, seen from outside looking in
                    let span = |p: DVec3| (p - anchor).dot(proj.right);
                    let corners = [lo, hi, DVec3::new(lo.x, hi.y, 0.0), DVec3::new(hi.x, lo.y, 0.0)];
                    corners.iter().map(|p| span(*p)).fold((f64::MAX, f64::MIN), |(a, b), s| (a.min(s), b.max(s)))
                };
                let x0 = ((v.x + v.w / 2.0 + (smin - 0.6) * k) * PT).max(v.x * PT + 2.0);
                let x1 = ((v.x + v.w / 2.0 + (smax + 0.6) * k) * PT).min((v.x + v.w) * PT - 60.0);
                for (name, h) in &v.levels {
                    let yy = y(proj.xy(anchor + DVec3::Z * (h - anchor.z))[1]);
                    crate::callouts::level(cv, pens, x0, x1, yy, name, &format!("{}{}", if h - base < -1e-3 { "-" } else { "+" }, crate::units::format((h - base).abs(), units)));
                }
            }
        }
    });
    Ok((label, Some(d)))
}

/// Pixels per paper millimetre a page's picture is drawn at, and the most along a side.
const ART_PX_PER_MM: f64 = 12.0;
const ART_MAX_PX: f64 = 4000.0;
/// The least a turned picture is drawn at: its edges must look straight, however few pixels it has itself.
const ART_LEAST_PX_PER_MM: f64 = 6.0;
/// The most pixels the pictures of one drawing are held in, read or redrawn, and those of a whole set of sheets. Past it
/// they are held coarser, all alike.
const ART_VIEW_PX: usize = 64_000_000;
const ART_SET_PX: usize = 192_000_000;
/// What each drawing still to come in a set can count on.
const ART_KEPT_BACK_PX: usize = 1_000_000;
/// The most pixels the pictures of a set may have in their files, together, each counted when it is read (some 300 photos of
/// 12 megapixels). A picture past it is left as a fill of its material's colour.
const ART_READ_PX: usize = 4_000_000_000;
/// The most pixels of pictures kept as they were read, for the other pages of a set.
const ART_KEEP_PX: usize = 48_000_000;

/// What the pictures of the drawings made together (a set of sheets) may hold, and the ones already read. In `Pens`.
#[derive(Debug)]
pub struct ArtPool(std::sync::Mutex<Art>);

#[derive(Debug)]
struct Art {
    left: usize,
    /// drawings with pictures still to come
    views: usize,
    read: usize,
    keep: usize,
    /// the pictures refused because `read` ran out
    short: std::collections::HashSet<ArtKey>,
    pictures: std::collections::HashMap<ArtKey, std::sync::Arc<image::RgbImage>>,
}

/// A picture by what is in it: the same one may be in several materials.
type ArtKey = (u64, usize);
fn art_key(data: &str) -> ArtKey {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    (h.finish(), data.len())
}

impl Default for ArtPool {
    fn default() -> Self {
        ArtPool::of(1)
    }
}

impl ArtPool {
    /// For `views` drawings with pictures.
    pub fn of(views: usize) -> Self {
        let views = views.max(1);
        ArtPool(std::sync::Mutex::new(Art { left: ART_SET_PX.min(ART_VIEW_PX.saturating_mul(views)), views, read: ART_READ_PX, keep: if views > 1 { ART_KEEP_PX } else { 0 }, short: Default::default(), pictures: Default::default() }))
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Art> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// How many pictures were past what may be read: they are left out, or coarser than their page shows.
    pub fn short(&self) -> usize {
        self.lock().short.len()
    }
    /// Set pixels aside for one drawing that would like `wanted`: as many as it gets.
    fn take(&self, wanted: f64) -> usize {
        let mut a = self.lock();
        let others = a.views.saturating_sub(1);
        let share = (a.left / a.views.max(1)).max(a.left.saturating_sub(others * ART_KEPT_BACK_PX)).min(ART_VIEW_PX);
        let got = share.min(wanted.ceil() as usize);
        a.left -= got;
        a.views = others.max(1);
        got
    }
    /// The picture `w` by `h` pixels. In a set it is kept as it was read, while there is room, so a page that shows it
    /// bigger than the last one doesn't read its file again. Past what may be read, the best copy there is.
    fn picture(&self, key: ArtKey, data: &str, native: (u32, u32), w: u32, h: u32) -> Option<std::sync::Arc<image::RgbImage>> {
        let fit = |img: std::sync::Arc<image::RgbImage>| {
            let (w, h) = (w.min(img.width()), h.min(img.height()));
            if img.dimensions() == (w, h) { img } else { std::sync::Arc::new(image::imageops::thumbnail(&*img, w, h)) }
        };
        crate::deadline::poll();
        let had = {
            let mut a = self.lock();
            let had = a.pictures.get(&key).cloned();
            let px = native.0 as usize * native.1 as usize;
            let enough = had.as_ref().is_some_and(|i| i.width() >= w && i.height() >= h);
            if enough {
                had
            } else if px > a.read {
                a.short.insert(key);
                Some(had?)
            } else {
                a.read -= px;
                None
            }
        };
        if let Some(img) = had {
            return Some(fit(img));
        }
        let read = std::sync::Arc::new(crate::texmap::decode_capped(data).ok()?);
        let img = fit(read.clone());
        let mut a = self.lock();
        let size = read.width() as usize * read.height() as usize;
        let whole = size <= a.keep;
        let kept = if whole { read } else { img.clone() };
        // (another page may have read it meanwhile)
        if a.pictures.get(&key).is_none_or(|i| i.width() < kept.width() || i.height() < kept.height()) {
            if whole {
                a.keep -= size;
            }
            a.pictures.insert(key, kept);
        }
        Some(img)
    }
}

/// Where a face lies on the page: its rings and the box around them. None when it is outside `rect`.
type Laid = (Vec<Vec<[f64; 2]>>, [f64; 2], [f64; 2]);
fn laid(f: &crate::components::WFace, proj: &Proj, rect: [f64; 4]) -> Option<Laid> {
    let rings: Vec<Vec<[f64; 2]>> = std::iter::once(&f.outer).chain(&f.holes).map(|r| r.iter().map(|p| proj.xy(*p)).collect()).collect();
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in rings.iter().flatten() {
        for a in 0..2 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let outside = rings[0].len() < 3 || hi[0] <= rect[0] || hi[1] <= rect[1] || lo[0] >= rect[0] + rect[2] || lo[1] >= rect[1] + rect[3];
    (!outside).then_some((rings, lo, hi))
}

/// Where a face's picture lies: by the face's corners, or by its place when a shape across it cut the face.
fn picture_corners(f: &crate::components::WFace, mat: &crate::model::Material) -> Option<Vec<[f64; 2]>> {
    match &f.uv {
        Some((o, _)) if o.len() == f.outer.len() => Some(o.iter().map(|t| t.map(f64::from)).collect()),
        _ => f.place.as_ref().and(mat.texture.as_ref()).map(|t| {
            let map = crate::texmap::Mapping::of_face(t, f);
            f.outer.iter().map(|p| map.uv(*p)).collect()
        }),
    }
}

/// How many pixels, across and up, the whole picture on `ring` needs for the page to show all it can. Endless when
/// the corners don't say (they lie in a line).
fn picture_need(ring: &[[f64; 2]], uv: &[[f64; 2]]) -> [f64; 2] {
    let from = |at: &[[f64; 2]], i: usize| [at[i][0] - at[0][0], at[i][1] - at[0][1]];
    let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let widest = |f: &dyn Fn(usize) -> f64| (1..uv.len()).max_by(|a, b| f(*a).total_cmp(&f(*b))).unwrap_or(0);
    let b = widest(&|i| from(uv, i)[0].hypot(from(uv, i)[1]));
    let c = widest(&|i| cross(from(uv, b), from(uv, i)).abs());
    let (t1, t2, p1, p2) = (from(uv, b), from(uv, c), from(ring, b), from(ring, c));
    let det = cross(t1, t2);
    // the page length of one whole picture along each of its sides (a hair less, so rounding doesn't add a pixel)
    let side = |a: f64, b: f64| {
        let n = ((p1[0] * a - p2[0] * b).hypot(p1[1] * a - p2[1] * b) / det.abs() * ART_PX_PER_MM - 1e-2).ceil();
        if n.is_finite() { n.max(1.0) } else { f64::INFINITY }
    };
    [side(t2[1], t1[1]), side(t2[0], t1[0])]
}

/// Does the picture stand straight on the box `lo`..`hi`, whole and the right way up?
fn stands_straight(ring: &[[f64; 2]], uv: &[[f64; 2]], lo: [f64; 2], hi: [f64; 2]) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    ring.len() == 4 && ring.iter().zip(uv).all(|(p, t)| near((p[0] - lo[0]) / (hi[0] - lo[0]), t[0]) && near((hi[1] - p[1]) / (hi[1] - lo[1]), t[1]))
}

/// The part of the box `lo`..`hi` inside `rect`.
fn inside(lo: [f64; 2], hi: [f64; 2], rect: [f64; 4]) -> ([f64; 2], [f64; 2]) {
    ([lo[0].max(rect[0]), lo[1].max(rect[1])], [hi[0].min(rect[0] + rect[2]), hi[1].min(rect[1] + rect[3])])
}

/// The pixels a turned picture is drawn with on the box `lo`..`hi`, `per_mm` to the millimetre.
fn turned_size(lo: [f64; 2], hi: [f64; 2], per_mm: f64) -> [f64; 2] {
    [0, 1].map(|a| ((hi[a] - lo[a]) * per_mm).floor().clamp(1.0, ART_MAX_PX))
}

/// One picture on a page: what it is, its size in its file, and the most pixels it is shown with anywhere on the page.
struct Shown<'a> {
    data: &'a str,
    native: (u32, u32),
    need: [f64; 2],
}

impl Shown<'_> {
    /// How many pixels a side a turned one is worth drawing with: no more than twice its own.
    fn per_mm(&self, need: [f64; 2]) -> f64 {
        let own = (self.native.0 as f64 / need[0]).max(self.native.1 as f64 / need[1]);
        (2.0 * own * ART_PX_PER_MM).clamp(ART_LEAST_PX_PER_MM, ART_PX_PER_MM)
    }
    fn size(&self, detail: f64) -> (u32, u32) {
        let side = |own: u32, need: f64| (own.min(crate::texmap::MAX_RENDER_SIDE) as f64).min(need * detail).floor().max(1.0) as u32;
        (side(self.native.0, self.need[0]), side(self.native.1, self.need[1]))
    }
}

/// The fills and pictures of a flat page (`drafting::PAGE_ART`), in the order they were made: a later one covers an
/// earlier one, as on the page they came from. Flat colour, no light or shadow.
fn page_art(m: &Model, proj: &Proj, rect: [f64; 4], pool: &ArtPool) -> Vec<Prim> {
    use std::collections::HashMap;
    let mut faces = m.world_faces();
    faces.sort_by_key(|f| f.face);
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    // each picture once, whichever materials it is in, with the most pixels it is shown with: it is held at that size, not
    // at its own
    let mut keys: HashMap<&str, ArtKey> = HashMap::new();
    let mut pictures: HashMap<ArtKey, Option<Shown>> = HashMap::new();
    let mut turned = Vec::new();
    for f in &faces {
        crate::deadline::poll();
        let Some((name, t)) = crate::texmap::of_face(m, f) else { continue };
        let Some(uv) = f.material.as_ref().and_then(|n| m.materials.get(n)).and_then(|mat| picture_corners(f, mat)) else { continue };
        let Some((rings, lo, hi)) = laid(f, proj, rect) else { continue };
        let need = picture_need(&rings[0], &uv);
        let key = *keys.entry(name).or_insert_with(|| art_key(&t.data));
        let shown = pictures.entry(key).or_insert_with(|| Some(Shown { data: &t.data, native: crate::safety::data_url_dimensions(&t.data).ok()?, need }));
        let Some(p) = shown else { continue };
        p.need = [p.need[0].max(need[0]), p.need[1].max(need[1])];
        if !stands_straight(&rings[0], &uv, lo, hi) {
            let (lo, hi) = inside(lo, hi, rect);
            turned.push(turned_size(lo, hi, p.per_mm(need)));
        }
    }
    // (a third more for the smaller copies)
    let held = pictures.values().flatten().map(|p| { let (w, h) = p.size(1.0); w as f64 * h as f64 * 4.0 / 3.0 }).sum::<f64>();
    let wanted = held + turned.iter().map(|[w, h]| w * h).sum::<f64>();
    let detail = if wanted > 0.0 { (pool.take(wanted) as f64 / wanted).sqrt().min(1.0) } else { 1.0 };
    // a picture and its halves, the half of each, and so on: one shown small many times is made small once
    let mut halves: HashMap<(ArtKey, u32), Option<std::sync::Arc<image::RgbImage>>> = HashMap::new();
    let mut out = Vec::new();
    for f in &faces {
        crate::deadline::poll();
        let Some((rings, lo, hi)) = laid(f, proj, rect) else { continue };
        let Some(mat) = f.material.as_ref().and_then(|n| m.materials.get(n)) else { continue };
        let picture = crate::texmap::of_face(m, f).and_then(|(name, _)| {
            let uv = picture_corners(f, mat)?;
            let key = *keys.get(name)?;
            let p = pictures.get(&key)?.as_ref()?;
            let need = picture_need(&rings[0], &uv);
            let (w, h) = p.size(detail);
            let half = (0..12).take_while(|k| (w >> (k + 1)) as f64 >= need[0] * detail && (h >> (k + 1)) as f64 >= need[1] * detail).count() as u32;
            let whole = halves.entry((key, 0)).or_insert_with(|| pool.picture(key, p.data, p.native, w, h)).clone()?;
            let img = halves.entry((key, half)).or_insert_with(|| Some(std::sync::Arc::new(image::imageops::thumbnail(&*whole, w >> half, h >> half)))).clone()?;
            Some((img, uv, p.per_mm(need) * detail))
        });
        let prim = match picture {
            Some((img, uv, _)) if stands_straight(&rings[0], &uv, lo, hi) => Prim::Image(ImagePrim { rgb: img, rect: [lo[0], lo[1], hi[0] - lo[0], hi[1] - lo[1]], jpeg: None, alpha: None }),
            Some((img, uv, per_mm)) => Prim::Image(turned_picture(&img, &rings[0], &uv, inside(lo, hi, rect), per_mm)),
            None => {
                let mut segs = Vec::new();
                for r in rings.iter().filter(|r| r.len() >= 3) {
                    segs.extend(r.iter().enumerate().map(|(i, p)| if i == 0 { Seg::M(*p) } else { Seg::L(*p) }));
                    segs.push(Seg::Z);
                }
                Prim::Path(PathPrim { segs, pen: None, fill: Some(Fill { rgb: mat.color.map(byte), even_odd: true }), prov: None })
            }
        };
        out.push(if mat.opacity < 1.0 { Prim::Group(Group { clip: None, alt: None, opacity: mat.opacity.max(0.0) as f64, children: std::sync::Arc::new(vec![prim]) }) } else { prim });
    }
    out
}

/// A turned picture, or a piece of one, drawn into the box `lo`..`hi` (what the page shows of it), `per_mm` pixels to the
/// millimetre and see-through where the box reaches past it.
fn turned_picture(img: &image::RgbImage, ring: &[[f64; 2]], uv: &[[f64; 2]], (lo, hi): ([f64; 2], [f64; 2]), per_mm: f64) -> ImagePrim {
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    let rect = [lo[0], lo[1], size[0], size[1]];
    let most = turned_size(lo, hi, per_mm).map(|n| n as u32);
    // three corners fix a flat map from the page to the picture: the first, the one furthest from it, and the one that
    // makes the biggest triangle with them (a cut face can have corners in line)
    let from = |i: usize| [ring[i][0] - ring[0][0], ring[i][1] - ring[0][1]];
    let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let widest = |f: &dyn Fn(usize) -> f64| (1..ring.len()).max_by(|a, b| f(*a).total_cmp(&f(*b))).unwrap_or(0);
    let b = widest(&|i| from(i)[0].hypot(from(i)[1]));
    let c = widest(&|i| cross(from(b), from(i)).abs());
    let (e1, e2) = (from(b), from(c));
    let det = cross(e1, e2);
    let mut turned = image::RgbaImage::from_pixel(most[0], most[1], image::Rgba([255, 255, 255, 0]));
    let step = [size[0] / most[0] as f64, size[1] / most[1] as f64];
    let mut cuts: Vec<f64> = Vec::new();
    for row in 0..most[1] {
        crate::deadline::poll();
        // where this row crosses the outline: inside from every odd crossing to the next
        let y = lo[1] + (row as f64 + 0.5) * step[1];
        cuts.clear();
        cuts.extend(ring.iter().zip(ring.iter().cycle().skip(1)).filter(|(p, q)| (p[1] <= y) != (q[1] <= y)).map(|(p, q)| p[0] + (y - p[1]) / (q[1] - p[1]) * (q[0] - p[0])));
        cuts.sort_by(f64::total_cmp);
        for span in cuts.chunks_exact(2) {
            let col = |x: f64| ((x - lo[0]) / step[0] - 0.5).ceil().clamp(0.0, most[0] as f64) as u32;
            for x in col(span[0])..col(span[1]) {
                let q = [lo[0] + (x as f64 + 0.5) * step[0] - ring[0][0], y - ring[0][1]];
                let (s, t) = (cross(q, e2) / det, cross(e1, q) / det);
                let at = [0, 1].map(|i| uv[0][i] + s * (uv[b][i] - uv[0][i]) + t * (uv[c][i] - uv[0][i]));
                if at.iter().all(|v| v.is_finite()) {
                    let [r, g, b] = crate::texmap::sample(img, at.map(|v| v.clamp(0.0, 1.0 - 1e-9))).map(|c| (c * 255.0).round() as u8);
                    turned.put_pixel(x, row, image::Rgba([r, g, b, 255]));
                }
            }
        }
    }
    ImagePrim::from_rgba(&turned, rect)
}

/// Paper millimeters per model meter for a view written on its own: the file is in model millimeters.
const FLAT_MM_PER_M: f64 = 1000.0;
/// How far past the drawing's reach the hidden-line pass looks, so a line on its edge isn't cut (mm).
const FLAT_MARGIN_MM: f64 = 1.0;

/// One view on its own as a flat page, for a 2D export (a DXF of what the camera sees): the same hidden-line
/// pass a sheet's parallel viewport uses, at 1:1 in model millimeters, with the drawing's lower left corner at the
/// origin and no frame, caption or title block. `v` names the view or gives the camera; the picture is always
/// parallel (a perspective camera contributes only the way it looks). Hidden parts are dashed when `v.beyond`.
pub(crate) fn flat_view(m: &Model, v: &ViewportSpec, pens: &Pens) -> Result<Page> {
    let Some((lo, hi)) = m.world_bounds() else { bail!("there is nothing to export: the model is empty") };
    if v.camera.is_none() && !STANDARD_VIEWS.contains(&v.view.as_str()) && !m.views.iter().any(|s| s.name == v.view) {
        bail!("there is no view called \"{}\": use a saved view's name or one of {}", v.view, STANDARD_VIEWS.join(", "));
    }
    let (look, _, _) = look_of(m, v, (lo + hi) / 2.0);
    if look.length_squared() < 1e-12 {
        bail!("the view \"{}\" looks at nothing", v.view);
    }
    // where the model's bounding box lands on the page, to size the page to it
    let probe = Proj::new(DVec3::ZERO, look, FLAT_MM_PER_M, [0.0, 0.0]);
    let (mut min, mut max) = ([f64::MAX; 2], [f64::MIN; 2]);
    for i in 0..8 {
        let corner = DVec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        let q = probe.xy(corner);
        for a in 0..2 {
            min[a] = min[a].min(q[a]);
            max[a] = max[a].max(q[a]);
        }
    }
    let (w, h) = (max[0] - min[0], max[1] - min[1]);
    let proj = Proj::new(DVec3::ZERO, look, FLAT_MM_PER_M, [-min[0], -min[1]]);
    let rect = [-FLAT_MARGIN_MM, -FLAT_MARGIN_MM, w + 2.0 * FLAT_MARGIN_MM, h + 2.0 * FLAT_MARGIN_MM];
    // export the view cut the way it is cut on screen (#811): the scene's section — set on the spec, or found by the
    // view's name — or, failing that, the model's active section. The far side of the plane is dropped and the faces
    // the plane slices are filled with their outline, as on a drawing sheet.
    let cut = clip_of(v)
        .or_else(|| section_of(v))
        .or_else(|| m.views.iter().find(|s| s.name == v.view).and_then(|s| s.section).map(|c| (DVec3::new(c[0], c[1], c[2]), DVec3::new(c[3], c[4], c[5]))))
        .or_else(|| m.active_sections.iter().find_map(|id| m.sections.iter().find(|s| s.id == *id)).map(|s| (DVec3::from(s.origin), DVec3::from(s.normal))))
        .map(|(o, n)| (o, n.normalize_or_zero()))
        .filter(|(_, n)| n.length_squared() > 0.5);
    let hv = View { m, proj: proj.clone(), rect, clip: cut, beyond: v.beyond, pens, inject_panic: false, cover: true };
    // (the DXF writer joins the pieces of an edge into one line)
    let mut items = hv.lines()?;
    if let Some((origin, look)) = cut {
        if let Ok(c) = pens.section(m, origin, look) {
            let to = |p: DVec3| proj.xy(p);
            for r in &c.regions {
                let mut segs = Vec::new();
                for ring in std::iter::once(&r.outer).chain(r.holes.iter()) {
                    for (i, p) in ring.iter().enumerate() {
                        let q = to(*p);
                        segs.push(if i == 0 { Seg::M(q) } else { Seg::L(q) });
                    }
                    segs.push(Seg::Z);
                }
                items.push(Prim::Path(PathPrim { segs, pen: Some(pens.for_cut(&m.drafting, r.tag.as_deref())), fill: Some(Fill { rgb: pens.cut_fill, even_odd: true }), prov: None }));
            }
            let thin = pens.ink(pens.thin);
            for (a, b) in &c.segments {
                items.push(Prim::Path(PathPrim { segs: vec![Seg::M(to(*a)), Seg::L(to(*b))], pen: Some(thin.clone()), fill: None, prov: None }));
            }
        }
    }
    Ok(Page { w, h, bg: None, title: v.view.clone(), items })
}

/// A perspective (or unscaled) view as a picture on the page.
fn raster(cv: &mut Cv, m: &Model, v: &ViewportSpec, pens: &Pens, sec: Option<(DVec3, DVec3)>, bounds: Option<(DVec3, DVec3)>, elev_dir: Option<DVec3>) {
    // drawings carry their own notes; the model's plan labels don't belong on elevations
    let mut o = RenderOpts { paper: true, grid: false, blueprint: pens.blueprint, annotations: !v.callouts, ..Default::default() };
    let px_per_mm = v.px_per_mm.unwrap_or(6.0).min(4000.0 / v.w.max(v.h));
    o.width = (v.w * px_per_mm) as u32;
    o.height = (v.h * px_per_mm) as u32;
    if let (Some((origin, look)), Some((lo, hi))) = (sec, bounds) {
        let center = (lo + hi) / 2.0;
        let eye = center - look * ((hi - lo).length() + 10.0);
        o.camera = Some(CameraSpec { eye: eye.to_array(), target: center.to_array(), fov: 40.0 });
        o.clip = Some([origin.x, origin.y, origin.z, look.x, look.y, look.z]);
    } else if let Some(c) = &v.camera {
        o.camera = Some(c.clone());
    } else if let Some(saved) = m.views.iter().find(|s| s.name == v.view) {
        o.camera = Some(CameraSpec { eye: saved.eye, target: saved.target, fov: saved.fov });
    } else if let (Some(d), Some((lo, hi))) = (elev_dir, bounds) {
        let center = (lo + hi) / 2.0;
        let eye = center + d * ((hi - lo).length() + 10.0);
        o.camera = Some(CameraSpec { eye: eye.to_array(), target: center.to_array(), fov: 40.0 });
    } else {
        o.view = v.view.clone();
    }
    if o.clip.is_none() {
        // the section cut of the scene it follows, as the 3D view shows it
        o.clip = clip_of(v).map(|(p, n)| [p.x, p.y, p.z, n.x, n.y, n.z]);
    }
    if let Some(s) = &v.scale {
        if let Ok(d) = scale_of(s) {
            o.parallel = true;
            o.ortho_height = Some(v.h * d / 1000.0);
        }
    }
    let img = render::render(m, &o);
    cv.push(Prim::Group(Group { clip: Some([v.x, v.y, v.w, v.h]), alt: None, opacity: 1.0, children: std::sync::Arc::new(vec![Prim::Image(ImagePrim::new(img, [v.x, v.y, v.w, v.h]))]) }));
}

#[cfg(test)]
mod art_tests {
    use super::*;
    use base64::Engine as _;

    fn picture(side: u32, shade: u8) -> String {
        let mut png = std::io::Cursor::new(Vec::new());
        image::GrayImage::from_pixel(side, side, image::Luma([shade])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png.into_inner()))
    }

    /// 0.3.28 security round 2: a picture shown a little bigger on each page was read from its file for every page.
    #[test]
    fn a_picture_that_grows_from_page_to_page_is_read_once() {
        let pool = ArtPool::of(200);
        let data = picture(1000, 90);
        for w in 100..300 {
            let img = pool.picture(art_key(&data), &data, (1000, 1000), w, w).unwrap();
            assert_eq!(img.dimensions(), (w, w));
        }
        assert_eq!(pool.lock().read, ART_READ_PX - 1_000_000);
    }

    /// Past what may be read, a picture is shown from the copy there is, and one never read isn't shown.
    #[test]
    fn past_what_may_be_read_the_best_copy_is_used() {
        let pool = ArtPool::of(1);
        let (a, b) = (picture(200, 10), picture(200, 20));
        assert_eq!(pool.picture(art_key(&a), &a, (200, 200), 50, 50).unwrap().width(), 50);
        pool.lock().read = 0;
        assert_eq!(pool.picture(art_key(&a), &a, (200, 200), 120, 120).unwrap().width(), 50);
        assert_eq!(pool.short(), 1);
        assert!(pool.picture(art_key(&b), &b, (200, 200), 50, 50).is_none());
        assert_eq!(pool.short(), 2, "both are told of");
    }

    /// Only so many are kept as they were read; the rest at the size they were asked for.
    #[test]
    fn what_is_kept_whole_has_a_limit() {
        let pool = ArtPool::of(9);
        pool.lock().keep = 100_000;
        for shade in 0..5 {
            let d = picture(200, shade);
            pool.picture(art_key(&d), &d, (200, 200), 20, 20).unwrap();
        }
        let a = pool.lock();
        assert_eq!(a.pictures.values().filter(|i| i.width() == 200).count(), 2);
        assert_eq!(a.pictures.values().filter(|i| i.width() == 20).count(), 3);
    }
}
