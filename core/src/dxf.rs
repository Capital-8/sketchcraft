//! DXF import (AutoCAD's interchange format; DWG files come through it via a
//! converter). Reads lines, polylines (with arc bulges), circles, arcs, 3D
//! faces, polyface meshes and block references, in their layers and units.
//! Each layer becomes a group tagged with the layer's name, with the layer's color, line weight and line type; a layer
//! that is off or frozen comes in hidden. A block that is a part (a door, a chair) becomes a component (see `part_layer`). Text and binary DXF are both read. Closed outlines
//! become faces, ready to push/pull, the way SketchUp imports CAD.

use std::collections::HashMap;

use anyhow::{bail, Result};
use glam::{DMat4, DVec3};

use crate::model::{Id, Model};

/// What one import made.
pub struct DxfResult {
    pub group: Id,
    pub layers: usize,
    pub faces: usize,
    pub edges: usize,
    /// units the drawing said it was in (or the ones assumed)
    pub units: String,
    pub skipped: usize,
    /// text labels and dimensions brought in as annotations
    pub labels: usize,
    pub dimensions: usize,
    /// where most of the drawing is (the 2nd to 98th percentile of its points),
    /// so the view can land on the plans and not a scaled-up sheet border
    pub focus: [DVec3; 2],
    /// layers that are off or frozen in the drawing: they came in hidden
    pub hidden_layers: usize,
    /// labels and dimensions left out because their layer is off or frozen
    pub hidden_labels: usize,
    /// blocks that came in as components, and how many times those are placed
    pub components: usize,
    pub placements: usize,
}

/// A layer as the drawing's layer table has it.
#[derive(Clone, Debug, Default)]
struct Layer {
    hidden: bool,
    frozen: bool,
    color: Option<[f32; 3]>,
    /// pen width in millimetres
    weight: Option<f64>,
    /// one of `drafting::LINE_STYLES`, when it isn't solid
    line: Option<&'static str>,
}

/// AutoCAD's numbered colors. None for 7 (black or white, whichever shows) and what isn't a color.
fn numbered_color(n: i64) -> Option<[f32; 3]> {
    let rgb = |r: u8, g: u8, b: u8| Some([r, g, b].map(|x| x as f32 / 255.0));
    match n {
        1 => rgb(255, 0, 0),
        2 => rgb(255, 255, 0),
        3 => rgb(0, 255, 0),
        4 => rgb(0, 255, 255),
        5 => rgb(0, 0, 255),
        6 => rgb(255, 0, 255),
        8 => rgb(128, 128, 128),
        9 => rgb(192, 192, 192),
        // 24 hues of 15 degrees, each in five brightnesses, full (even) and half (odd) strength
        10..=249 => {
            let hue = (n / 10 - 1) as f32 * 0.25;
            let bright = [1.0, 0.65, 0.5, 0.3, 0.15][(n % 10 / 2) as usize];
            let pale = if n % 2 == 1 { 0.5 } else { 0.0 };
            let part = |shift: f32| ((((hue + shift) % 6.0) - 3.0).abs() - 1.0).clamp(0.0, 1.0);
            Some([0.0, 4.0, 2.0].map(|shift| (part(shift) * (1.0 - pale) + pale) * bright))
        }
        250..=255 => {
            let g = [51, 91, 132, 173, 214, 255][(n - 250) as usize];
            rgb(g, g, g)
        }
        _ => None,
    }
}

/// The layer table, by lowercased name (names don't mind case), from the TABLES section.
fn layer_table(ps: &[(i32, String)]) -> HashMap<String, Layer> {
    let ents = entities(ps);
    // a line type by its name when it is a usual one, else by whether it has gaps
    let mut lines: HashMap<String, &'static str> = HashMap::new();
    for e in ents.iter().filter(|e| e.kind == "LTYPE") {
        let name = e.s(2).unwrap_or("").to_lowercase();
        let gaps = e.codes.iter().any(|(c, v)| *c == 49 && v.trim().parse::<f64>().is_ok_and(|x| x < 0.0));
        if !gaps {
            continue;
        }
        let style = if ["center", "dashdot", "phantom", "divide"].iter().any(|x| name.contains(x)) { "center" } else if name.contains("hidden") || name.contains("dot") { "hidden" } else { "dashed" };
        lines.insert(name, style);
    }
    let mut out = HashMap::new();
    for e in ents.iter().filter(|e| e.kind == "LAYER") {
        let Some(name) = e.s(2).filter(|n| !n.is_empty()) else { continue };
        let number = e.i(62);
        out.insert(
            name.to_lowercase(),
            Layer {
                // off is a negative color, frozen a flag
                hidden: number < 0 || e.i(70) & 1 == 1,
                frozen: e.i(70) & 1 == 1,
                color: match e.f(420) {
                    Some(c) if c >= 0.0 => Some([16, 8, 0].map(|k| ((c as i64 >> k) & 255) as f32 / 255.0)),
                    _ => numbered_color(number.saturating_abs()),
                },
                weight: e.f(370).filter(|w| *w > 0.0).map(|w| (w / 100.0).clamp(crate::drafting::WEIGHT_RANGE.0, crate::drafting::WEIGHT_RANGE.1)),
                line: e.s(6).and_then(|l| lines.get(&l.to_lowercase()).copied()),
            },
        );
    }
    out
}

#[derive(Clone, Debug)]
enum Shape {
    /// an open run of points
    Path(Vec<DVec3>),
    /// a closed outline (a face if flat)
    Loop(Vec<DVec3>),
    /// a 3D face
    Face(Vec<DVec3>),
    /// a text label, and how it lies in the drawing
    Text(DVec3, String, Option<Box<crate::model::FlatText>>),
    /// a linear dimension: measured points and the offset to its line
    Dim(DVec3, DVec3, DVec3),
    /// a filled region: its boundary loops (outlines and islands)
    Hatch(Vec<Vec<DVec3>>),
    /// a dimension our dimensions can't draw (angle, radius, diameter): a
    /// label with a leader; the text is made once the units are known
    Measure { at: DVec3, leader: DVec3, value: Measured, text: Option<String> },
}

#[derive(Clone, Copy, Debug)]
enum Measured {
    Radius(f64),
    Diameter(f64),
    Angle(f64),
}

/// Points along a B-spline or NURBS curve (de Boor), `per` samples per span.
fn spline_curve(ctrl: &[DVec3], weights: &[f64], knots: &[f64], p: usize, per: usize) -> Vec<DVec3> {
    let n = ctrl.len();
    if p == 0 || n <= p || knots.len() != n + p + 1 {
        return ctrl.to_vec();
    }
    let w = |i: usize| if weights.len() == n { weights[i].max(1e-12) } else { 1.0 };
    let (u0, u1) = (knots[p], knots[n]);
    if !(u1 > u0) {
        return ctrl.to_vec();
    }
    let spans = (p..n).filter(|&k| knots[k + 1] > knots[k]).count().max(1);
    let total = (spans * per).clamp(2, 4000);
    (0..=total)
        .map(|j| {
            let u = (u0 + (u1 - u0) * j as f64 / total as f64).min(u1);
            // the knot span holding u (the last non-empty one at the very end)
            let mut k = p;
            while k + 1 < n && knots[k + 1] <= u {
                k += 1;
            }
            // homogeneous de Boor
            let mut d: Vec<(DVec3, f64)> = (0..=p).map(|r| {
                let i = k + r - p;
                (ctrl[i] * w(i), w(i))
            }).collect();
            for r in 1..=p {
                for jj in (r..=p).rev() {
                    let i = k + jj - p;
                    let den = knots[i + p + 1 - r] - knots[i];
                    let a = if den.abs() < 1e-15 { 0.0 } else { (u - knots[i]) / den };
                    d[jj] = (d[jj - 1].0 * (1.0 - a) + d[jj].0 * a, d[jj - 1].1 * (1.0 - a) + d[jj].1 * a);
                }
            }
            d[p].0 / d[p].1
        })
        .collect()
}

/// A smooth curve through fit points (centripetal Catmull-Rom), `per`
/// samples between each pair.
fn through(fit: &[DVec3], per: usize) -> Vec<DVec3> {
    if fit.len() < 3 {
        return fit.to_vec();
    }
    let n = fit.len();
    let at = |i: isize| -> DVec3 {
        if i < 0 {
            fit[0] * 2.0 - fit[1]
        } else if i as usize >= n {
            fit[n - 1] * 2.0 - fit[n - 2]
        } else {
            fit[i as usize]
        }
    };
    let mut out = vec![fit[0]];
    for i in 0..n - 1 {
        let (p0, p1, p2, p3) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        let k = |a: DVec3, b: DVec3| a.distance(b).sqrt().max(1e-12);
        let (t1, t2, t3) = (k(p0, p1), k(p1, p2), k(p2, p3));
        let (t0, t1, t2, t3) = (0.0, t1, t1 + t2, t1 + t2 + t3);
        for s in 1..=per {
            let t = t1 + (t2 - t1) * s as f64 / per as f64;
            let a1 = p0 * ((t1 - t) / (t1 - t0)) + p1 * ((t - t0) / (t1 - t0));
            let a2 = p1 * ((t2 - t) / (t2 - t1)) + p2 * ((t - t1) / (t2 - t1));
            let a3 = p2 * ((t3 - t) / (t3 - t2)) + p3 * ((t - t2) / (t3 - t2));
            let b1 = a1 * ((t2 - t) / (t2 - t0)) + a2 * ((t - t0) / (t2 - t0));
            let b2 = a2 * ((t3 - t) / (t3 - t1)) + a3 * ((t - t1) / (t3 - t1));
            out.push(b1 * ((t2 - t) / (t2 - t1)) + b2 * ((t - t1) / (t2 - t1)));
        }
    }
    out
}

/// Points of x/y(/z) triples for one code (10 → 10, 20, 30) in the order given.
fn triples(codes: &[(i32, String)], x: i32) -> Vec<DVec3> {
    let mut out = vec![];
    for (c, v) in codes {
        let v = v.trim().parse::<f64>().unwrap_or(0.0);
        if *c == x {
            out.push(DVec3::new(v, 0.0, 0.0));
        } else if *c == x + 10 {
            if let Some(q) = out.last_mut() {
                q.y = v;
            }
        } else if *c == x + 20 {
            if let Some(q) = out.last_mut() {
                q.z = v;
            }
        }
    }
    out
}

/// Points on an ellipse: center, major axis (from the center), minor axis,
/// from parameter t0 to t1 (radians, counter-clockwise).
fn ellipse_pts(c: DVec3, major: DVec3, minor: DVec3, t0: f64, t1: f64, tol: f64) -> (Vec<DVec3>, bool) {
    let mut sweep = (t1 - t0).rem_euclid(std::f64::consts::TAU);
    if sweep < 1e-9 {
        sweep = std::f64::consts::TAU;
    }
    let full = sweep >= std::f64::consts::TAU - 1e-9;
    let n = arc_steps(sweep, major.length().max(minor.length()), tol).max(if full { 16 } else { 2 });
    let mut pts: Vec<DVec3> = (0..=n).map(|k| {
        let t = t0 + sweep * k as f64 / n as f64;
        c + major * t.cos() + minor * t.sin()
    }).collect();
    if full {
        pts.pop();
    }
    (pts, full)
}

/// A HATCH's boundary loops, read in order (paths of lines, arcs, ellipse
/// arcs, splines, or polylines). None when the data doesn't add up.
fn hatch_loops(e: &Ent, tol: f64) -> Option<Vec<Vec<DVec3>>> {
    let c = &e.codes;
    let start = c.iter().position(|(k, _)| *k == 91)?;
    let num = |i: usize, want: i32| -> Option<f64> { c.get(i).filter(|(k, _)| *k == want).and_then(|(_, v)| v.trim().parse().ok()) };
    let paths = num(start, 91)? as usize;
    if paths > 10_000 {
        return None;
    }
    let mut i = start + 1;
    let mut loops = vec![];
    for _ in 0..paths {
        let flags = num(i, 92)? as i64;
        i += 1;
        let mut pts: Vec<DVec3> = vec![];
        if flags & 2 != 0 {
            let has_bulge = num(i, 72)? != 0.0;
            i += 1;
            if num(i, 73).is_some() {
                i += 1;
            }
            let n = num(i, 93)? as usize;
            i += 1;
            let mut vs = vec![];
            for _ in 0..n.min(1_000_000) {
                let x = num(i, 10)?;
                let y = num(i + 1, 20)?;
                i += 2;
                let mut b = 0.0;
                if has_bulge && num(i, 42).is_some() {
                    b = num(i, 42)?;
                    i += 1;
                }
                vs.push((DVec3::new(x, y, 0.0), b));
            }
            pts = bulged(&vs, true, tol);
        } else {
            let n = num(i, 93)? as usize;
            i += 1;
            for _ in 0..n.min(1_000_000) {
                let kind = num(i, 72)? as i64;
                i += 1;
                let mut seg: Vec<DVec3> = match kind {
                    1 => {
                        let v = [num(i, 10)?, num(i + 1, 20)?, num(i + 2, 11)?, num(i + 3, 21)?];
                        i += 4;
                        vec![DVec3::new(v[0], v[1], 0.0), DVec3::new(v[2], v[3], 0.0)]
                    }
                    2 => {
                        let (cx, cy, r, a0, a1) = (num(i, 10)?, num(i + 1, 20)?, num(i + 2, 40)?, num(i + 3, 50)?, num(i + 4, 51)?);
                        let ccw = num(i + 5, 73)? != 0.0;
                        i += 6;
                        let ctr = DVec3::new(cx, cy, 0.0);
                        let mut a = arc(ctr, r, a0, a1, tol);
                        if !ccw {
                            // clockwise arcs are stored mirrored
                            for q in &mut a {
                                q.y = 2.0 * cy - q.y;
                            }
                        }
                        a
                    }
                    3 => {
                        let (cx, cy, mx, my, ratio, a0, a1) = (num(i, 10)?, num(i + 1, 20)?, num(i + 2, 11)?, num(i + 3, 21)?, num(i + 4, 40)?, num(i + 5, 50)?, num(i + 6, 51)?);
                        let ccw = num(i + 7, 73)? != 0.0;
                        i += 8;
                        let major = DVec3::new(mx, my, 0.0);
                        let minor = DVec3::new(-my, mx, 0.0) * ratio;
                        let (mut a, _) = ellipse_pts(DVec3::new(cx, cy, 0.0), major, minor, a0.to_radians(), a1.to_radians(), tol);
                        if !ccw {
                            for q in &mut a {
                                q.y = 2.0 * cy - q.y;
                            }
                        }
                        a
                    }
                    4 => {
                        let p = num(i, 94)? as usize;
                        let rational = num(i + 1, 73)? != 0.0;
                        i += 3; // 94, 73, 74
                        let nk = num(i, 95)? as usize;
                        let nc = num(i + 1, 96)? as usize;
                        i += 2;
                        if nk > 100_000 || nc > 100_000 {
                            return None;
                        }
                        let mut knots = vec![];
                        for _ in 0..nk {
                            knots.push(num(i, 40)?);
                            i += 1;
                        }
                        let (mut ctrl, mut ws) = (vec![], vec![]);
                        for _ in 0..nc {
                            ctrl.push(DVec3::new(num(i, 10)?, num(i + 1, 20)?, 0.0));
                            i += 2;
                            if rational && num(i, 42).is_some() {
                                ws.push(num(i, 42)?);
                                i += 1;
                            }
                        }
                        // fit points and end tangents (newer files)
                        if let Some(nf) = num(i, 97) {
                            if c.get(i + 1).is_some_and(|(k, _)| *k == 11) {
                                i += 1 + 2 * nf as usize;
                                for t in [12, 13] {
                                    if num(i, t).is_some() {
                                        i += 2;
                                    }
                                }
                            }
                        }
                        spline_curve(&ctrl, &ws, &knots, p, 12)
                    }
                    _ => return None,
                };
                // join the edges end to end
                if let (Some(last), Some(first)) = (pts.last(), seg.first()) {
                    if last.distance(*first) < 1e-9 {
                        seg.remove(0);
                    }
                }
                pts.extend(seg);
            }
            if pts.len() > 1 && pts[0].distance(*pts.last().unwrap()) < 1e-9 {
                pts.pop();
            }
        }
        // the boundary objects it was made from (handles)
        if let Some(nb) = num(i, 97) {
            i += 1 + nb as usize;
        }
        if pts.len() >= 3 {
            loops.push(pts);
        }
    }
    Some(loops)
}

/// Plain text from DXF TEXT/MTEXT: formatting codes out, specials in; its lines are kept, each with single spaces.
fn plain_text(raw: &str) -> String {
    let mut out = String::new();
    let mut it = raw.chars().peekable();
    while let Some(c) = it.next() {
        crate::deadline::poll();
        match c {
            '\\' => match it.next() {
                Some('P' | 'X') => out.push('\n'),
                Some('~') => out.push(' '),
                Some(c @ ('\\' | '{' | '}')) => out.push(c),
                Some('L' | 'l' | 'O' | 'o' | 'K' | 'k') => {}
                Some('U') if it.peek() == Some(&'+') => {
                    it.next();
                    let hex: String = (0..4).filter_map(|_| it.next()).collect();
                    if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(ch);
                    }
                }
                Some('S') => {
                    // stacked fraction "1^2;" or "1#2;"
                    for c in it.by_ref() {
                        if c == ';' {
                            break;
                        }
                        out.push(if c == '^' || c == '#' { '/' } else { c });
                    }
                }
                // \A1; \C3; \fArial|b0; \H2.5; ... : codes with an argument up to ';'
                Some(_) => {
                    for c in it.by_ref() {
                        if c == ';' {
                            break;
                        }
                    }
                }
                None => {}
            },
            '{' | '}' => {}
            '%' if it.peek() == Some(&'%') => {
                it.next();
                match it.next().map(|c| c.to_ascii_lowercase()) {
                    Some('c') => out.push('\u{2300}'),
                    Some('d') => out.push('\u{b0}'),
                    Some('p') => out.push('\u{b1}'),
                    Some('%') => out.push('%'),
                    _ => {}
                }
            }
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    let lines: Vec<String> = out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    lines.join("\n").trim().to_string()
}

/// Break a paragraph's lines at spaces so that none is wider than `width` letter heights (MTEXT's own box).
fn wrapped(text: &str, width: f64) -> String {
    use crate::draft::font;
    let long = |s: &str| font::width(s, 1.0 / font::CAPITAL, false) > width;
    let mut out: Vec<String> = vec![];
    for line in text.lines() {
        let mut now = String::new();
        for word in line.split(' ') {
            crate::deadline::poll();
            let with = if now.is_empty() { word.to_string() } else { format!("{now} {word}") };
            if !now.is_empty() && long(&with) {
                out.push(std::mem::replace(&mut now, word.to_string()));
            } else {
                now = with;
            }
        }
        out.push(now);
    }
    out.join("\n")
}

/// The longest text one label keeps, in characters.
const MAX_NOTE: usize = 2_000;

/// How a TEXT, ATTRIB or MTEXT lies: its size, its direction and where its point sits in it, after `t` (the block's
/// place) and `o` (the entity's own axes).
fn text_lie(e: &Ent, t: DMat4, o: DMat4) -> Option<Box<crate::model::FlatText>> {
    let height = e.f(40).filter(|h| *h > 0.0)?;
    let (along, up, mut align) = if e.kind == "MTEXT" {
        let normal = o.transform_vector3(DVec3::Z);
        // its direction, or its angle: whichever the file has
        let along = if e.f(11).is_some() {
            e.p(11)
        } else {
            let (sin, cos) = e.f(50).unwrap_or(0.0).to_radians().sin_cos();
            o.transform_vector3(DVec3::new(cos, sin, 0.0))
        };
        let along = along.try_normalize()?;
        // 1 to 9: top left, top middle, top right, middle left ...
        let k = (e.i(71).clamp(1, 9) - 1) as usize;
        (along, normal.cross(along), [(k % 3) as f64 / 2.0, 1.0 - (k / 3) as f64 / 2.0])
    } else {
        let across = e.i(72);
        // 3 and 5 fit the text between its two points
        let dir = if matches!(across, 3 | 5) && e.f(11).is_some() { e.p(11) - e.p(10) } else { DVec3::ZERO };
        let dir = dir.try_normalize().unwrap_or_else(|| {
            let (sin, cos) = e.f(50).unwrap_or(0.0).to_radians().sin_cos();
            DVec3::new(cos, sin, 0.0)
        });
        let up = e.i(if e.kind == "ATTRIB" { 74 } else { 73 });
        let align = match (across, up) {
            (4, _) => [0.5, 0.5],
            (a, u) => [[0.0, 0.5, 1.0].get(a as usize).copied().unwrap_or(0.0), if u == 2 { 0.5 } else if u == 3 { 1.0 } else { 0.0 }],
        };
        (o.transform_vector3(dir), o.transform_vector3(DVec3::Z.cross(dir)), align)
    };
    let (mut along, up) = (t.transform_vector3(along), t.transform_vector3(up * height));
    // in a mirrored block the letters still read the right way round
    if along.cross(up).z < 0.0 {
        along = -along;
        align[0] = 1.0 - align[0];
    }
    crate::model::FlatText::new(up.length(), along, up, align).map(Box::new)
}

#[derive(Clone, Debug)]
struct Ent {
    kind: String,
    codes: Vec<(i32, String)>,
    /// POLYLINE's vertices (each a VERTEX entity)
    verts: Vec<Vec<(i32, String)>>,
}

impl Ent {
    fn f(&self, code: i32) -> Option<f64> {
        self.codes.iter().find(|(c, _)| *c == code).and_then(|(_, v)| v.trim().parse().ok())
    }
    fn s(&self, code: i32) -> Option<&str> {
        self.codes.iter().find(|(c, _)| *c == code).map(|(_, v)| v.trim())
    }
    fn i(&self, code: i32) -> i64 {
        self.f(code).unwrap_or(0.0) as i64
    }
    fn p(&self, x: i32) -> DVec3 {
        DVec3::new(self.f(x).unwrap_or(0.0), self.f(x + 10).unwrap_or(0.0), self.f(x + 20).unwrap_or(0.0))
    }
    fn layer(&self) -> String {
        self.s(8).filter(|s| !s.is_empty()).unwrap_or("0").to_string()
    }
}

/// Group-code / value pairs.
fn pairs(text: &str) -> Result<Vec<(i32, String)>> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(code) = lines.next() {
        crate::deadline::poll();
        let code = code.trim();
        if code.is_empty() {
            continue;
        }
        let Ok(c) = code.parse::<i32>() else { bail!("this isn't a DXF file SketchCraft can read (a line that should be a number isn't one)") };
        let v = lines.next().unwrap_or("").to_string();
        out.push((c, v));
    }
    Ok(out)
}

/// How a binary DXF starts.
const BINARY: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";

/// Group-code / value pairs of a binary DXF: the same pairs as the text form, each value in the size its code has.
fn binary_pairs(bytes: &[u8]) -> Result<Vec<(i32, String)>> {
    const CUT: &str = "this DXF file is cut short or damaged";
    let mut at = BINARY.len();
    let take = |at: &mut usize, n: usize| -> Result<&[u8]> {
        let b = at.checked_add(n).and_then(|end| bytes.get(*at..end)).ok_or_else(|| anyhow::anyhow!(CUT))?;
        *at += n;
        Ok(b)
    };
    // codes are two bytes since AutoCAD R13, and one before it: the first is 0, followed by "SECTION"
    let wide = bytes.get(at + 1) == Some(&0);
    let mut out = Vec::new();
    while at < bytes.len() {
        crate::deadline::poll();
        let code = if wide {
            let b = take(&mut at, 2)?;
            i16::from_le_bytes([b[0], b[1]]) as i32
        } else {
            match take(&mut at, 1)?[0] {
                255 => {
                    let b = take(&mut at, 2)?;
                    i16::from_le_bytes([b[0], b[1]]) as i32
                }
                c => c as i32,
            }
        };
        let value = match code {
            10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => f64::from_le_bytes(take(&mut at, 8)?.try_into()?).to_string(),
            60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => i16::from_le_bytes(take(&mut at, 2)?.try_into()?).to_string(),
            90..=99 | 420..=429 | 440..=459 | 1071 => i32::from_le_bytes(take(&mut at, 4)?.try_into()?).to_string(),
            160..=169 => i64::from_le_bytes(take(&mut at, 8)?.try_into()?).to_string(),
            290..=299 => take(&mut at, 1)?[0].to_string(),
            // a run of raw bytes (a preview, a proxy): nothing here reads them
            310..=319 | 1004 => {
                let n = take(&mut at, 1)?[0] as usize;
                take(&mut at, n)?;
                String::new()
            }
            _ => {
                let n = bytes[at..].iter().position(|b| *b == 0).ok_or_else(|| anyhow::anyhow!(CUT))?;
                let text = String::from_utf8_lossy(take(&mut at, n)?).into_owned();
                at += 1;
                text
            }
        };
        let end = code == 0 && value == "EOF";
        out.push((code, value));
        if end {
            break;
        }
    }
    Ok(out)
}

/// Split a run of pairs into entities (each starts at a 0 code).
fn entities(ps: &[(i32, String)]) -> Vec<Ent> {
    let mut out: Vec<Ent> = Vec::new();
    for (c, v) in ps {
        if *c == 0 {
            let kind = v.trim().to_string();
            if kind == "VERTEX" {
                if let Some(last) = out.last_mut().filter(|e| e.kind == "POLYLINE") {
                    last.verts.push(Vec::new());
                    continue;
                }
            }
            if kind == "SEQEND" {
                continue;
            }
            out.push(Ent { kind, codes: Vec::new(), verts: Vec::new() });
        } else if let Some(e) = out.last_mut() {
            if e.kind == "POLYLINE" && !e.verts.is_empty() {
                e.verts.last_mut().unwrap().push((*c, v.clone()));
            } else {
                e.codes.push((*c, v.clone()));
            }
        }
    }
    out
}

/// AutoCAD's arbitrary axis algorithm: the entity's own (OCS) axes for an extrusion direction.
fn ocs(n: DVec3) -> DMat4 {
    let n = n.normalize_or(DVec3::Z);
    if (n - DVec3::Z).length() < 1e-9 {
        return DMat4::IDENTITY;
    }
    let ax = if n.x.abs() < 1.0 / 64.0 && n.y.abs() < 1.0 / 64.0 { DVec3::Y.cross(n) } else { DVec3::Z.cross(n) }.normalize();
    let ay = n.cross(ax).normalize();
    DMat4::from_cols(ax.extend(0.0), ay.extend(0.0), n.extend(0.0), glam::DVec4::W)
}

/// How far a curve's segments may stray from the true curve, in meters (in
/// the model). Small arcs get fewer segments: a revision cloud's thousands of
/// tiny scallops become one segment each, not fifteen.
const CURVE_TOLERANCE: f64 = 0.0005;

/// Segments for an arc of `sweep` radians and radius `r`: 48 to a full turn
/// at most, fewer when fewer stay within `tol` (same units as `r`).
fn arc_steps(sweep: f64, r: f64, tol: f64) -> usize {
    let by_angle = ((sweep.abs() / std::f64::consts::TAU * 48.0).ceil() as usize).max(2);
    if !(tol > 0.0) || !r.is_finite() {
        return by_angle;
    }
    if r <= tol {
        return 1;
    }
    let per = 2.0 * (1.0 - tol / r).acos();
    by_angle.min(((sweep.abs() / per).ceil() as usize).max(1))
}

/// Points along an arc (center, radius, start and end angle in degrees,
/// counter-clockwise); `tol` is the allowed error in the arc's own units.
fn arc(c: DVec3, r: f64, a0: f64, a1: f64, tol: f64) -> Vec<DVec3> {
    let mut sweep = (a1 - a0).rem_euclid(360.0);
    if sweep < 1e-9 {
        sweep = 360.0;
    }
    let full = sweep >= 360.0;
    let n = arc_steps(sweep.to_radians(), r, tol).max(if full { 8 } else { 1 });
    (0..=n)
        .map(|k| {
            let a = (a0 + sweep * k as f64 / n as f64).to_radians();
            c + DVec3::new(a.cos(), a.sin(), 0.0) * r
        })
        .collect()
}

/// A polyline's points, with arc bulges between them turned into segments.
fn bulged(pts: &[(DVec3, f64)], closed: bool, tol: f64) -> Vec<DVec3> {
    let mut out = Vec::new();
    let n = pts.len();
    for i in 0..n {
        let (p, bulge) = pts[i];
        out.push(p);
        if !closed && i == n - 1 {
            break;
        }
        let q = pts[(i + 1) % n].0;
        if bulge.abs() > 1e-9 {
            // bulge = tan(sweep / 4); the arc runs counter-clockwise when positive
            let sweep = 4.0 * bulge.atan();
            let chord = q - p;
            let l = chord.truncate().length();
            if l < 1e-12 {
                continue;
            }
            let r = (l / (2.0 * (sweep / 2.0).sin())).abs();
            let mid = (p + q) / 2.0;
            // left of the chord; the sign of tan puts it on the right side when it should be
            let left = DVec3::new(-chord.y, chord.x, 0.0).normalize();
            let c = mid + left * ((l / 2.0) / (sweep / 2.0).tan());
            let a0 = (p.y - c.y).atan2(p.x - c.x);
            let steps = arc_steps(sweep, r, tol);
            for k in 1..steps {
                let a = a0 + sweep * k as f64 / steps as f64;
                out.push(DVec3::new(c.x + r * a.cos(), c.y + r * a.sin(), p.z + (q.z - p.z) * k as f64 / steps as f64));
            }
        }
    }
    out
}

/// Block references can nest and multiply (a small file can ask for billions
/// of shapes), so the whole expansion has a budget: shapes drawn, entities
/// visited and seconds spent. Past any of them the import is refused whole
/// (and the expansion stops at once), because the model builder is far slower
/// than the expansion and a half-drawn plan is worse than an error.
const MAX_SHAPES: usize = 400_000;
const MAX_VISITS: usize = 2_000_000;
const MAX_SECONDS: u64 = 10;

thread_local! {
    static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static OVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// a block reference was expanded (so a refusal can say whether that was the cause)
    static EXPANDED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STARTED: std::cell::Cell<Option<crate::clock::Instant>> = const { std::cell::Cell::new(None) };
}

/// The whole import (expansion and model building) must finish in this long.
const MAX_IMPORT_SECONDS: u64 = 15;

thread_local! {
    static IMPORT_STARTED: std::cell::Cell<Option<crate::clock::Instant>> = const { std::cell::Cell::new(None) };
}

/// The most edges and faces one import may make. Crossing lines make a face for
/// every cell they enclose (n lines each way: n squared), so the output is capped
/// as well as the time.
const MAX_EDGES: usize = 750_000;
const MAX_FACES: usize = 400_000;
/// Most places lines may be cut where they cross, in one level of one layer.
const MAX_CUTS: usize = 2_000_000;

thread_local! {
    static STOPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Has the import used up its time (or its output budget)? Once true it stays true, so every
/// loop that grows with the drawing can bail and the build ends at once.
fn late() -> bool {
    if STOPPED.with(|s| s.get()) {
        return true;
    }
    if IMPORT_STARTED.with(|s| s.get().is_some_and(|t| t.elapsed().as_secs() >= MAX_IMPORT_SECONDS)) {
        STOPPED.with(|s| s.set(true));
        return true;
    }
    false
}

/// Count `n` units of work; the clock is read about every 2,000 units (cheap enough for the innermost
/// loops). True when the import must stop.
fn tick(n: usize) -> bool {
    let w = WORK.with(|w| {
        let v = w.get() + n;
        w.set(v);
        v
    });
    if w >> 11 != (w - n.min(w)) >> 11 || n >= 2048 {
        return late();
    }
    STOPPED.with(|s| s.get())
}

/// Stop the import now (an output budget was passed).
fn stop() {
    STOPPED.with(|s| s.set(true));
}

/// Count one visit; true (and flagged) when the budget is spent.
fn spent(n: usize, shapes_so_far: usize) -> bool {
    let visits = VISITS.with(|v| {
        v.set(v.get() + n);
        v.get()
    });
    let late = STARTED.with(|s| s.get().is_some_and(|t| t.elapsed().as_secs() >= MAX_SECONDS));
    if visits > MAX_VISITS || shapes_so_far > MAX_SHAPES || late {
        OVER.with(|o| o.set(true));
    }
    OVER.with(|o| o.get())
}

/// The drawing's blocks.
#[derive(Default)]
struct Blocks {
    /// name → (base point, entities)
    named: HashMap<String, (DVec3, Vec<Ent>)>,
    /// the ones the file places more than once
    repeated: std::collections::HashSet<String>,
}

/// One block reference that can be a component: the shapes it drew (`range` of the drawing's), and where it sits.
struct Place {
    block: String,
    /// the layer whose group it goes in
    layer: String,
    /// it draws on more than one layer
    mixed: bool,
    range: std::ops::Range<usize>,
    /// from the block's own units, with its base point at the origin, to the model
    xf: DMat4,
}

/// Blocks wider than this (meters) stay loose shapes in their layers: a floor plan or a sheet's border, not a part ...
const MAX_PART: f64 = 10.0;
/// ... and so do ones placed only once that are wider than this: a small building pasted in as one block.
const MAX_LONE_PART: f64 = 4.0;

/// The one layer a block reference draws on (Some(None): several), for one that can become a component. None when it
/// has to stay loose:
/// - a wall layer's shapes are what Raise walls builds from
/// - a hatch is cut and matched against the faces of the whole drawing, and so is a flat face
fn part_layer(drawn: &[(String, Shape)], repeated: bool) -> Option<Option<String>> {
    let (mut layer, mut mixed): (Option<&String>, bool) = (None, false);
    let (mut lo, mut hi, mut solid) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN), false);
    for (l, s) in drawn {
        let pts = match s {
            Shape::Path(p) | Shape::Loop(p) => p,
            Shape::Face(p) => {
                solid = true;
                p
            }
            Shape::Hatch(_) => return None,
            // labels and dimensions go to the drawing itself either way
            Shape::Text(..) | Shape::Dim(..) | Shape::Measure { .. } => continue,
        };
        let first = layer.is_none();
        if *layer.get_or_insert(l) != l {
            mixed = true;
        }
        // (the name is looked at when it changes, not for every line)
        if (first || mixed) && wallish(l) {
            return None;
        }
        for q in pts {
            lo = lo.min(*q);
            hi = hi.max(*q);
        }
    }
    let size = hi - lo;
    let fits = size.is_finite() && size.max_element() <= if repeated { MAX_PART } else { MAX_LONE_PART };
    let layer = layer?;
    (fits && !(solid && size.z < 1e-6)).then(|| (!mixed).then(|| layer.clone()))
}

/// The components made from blocks: a block's lines once, placed many times.
#[derive(Default)]
struct Parts {
    /// block name → its definitions, each with the scale it was drawn at
    made: HashMap<String, Vec<(f64, Id)>>,
}

impl Parts {
    /// Place one block reference in `group`. Returns the faces and edges it shows.
    fn place(&mut self, m: &mut Model, blocks: &Blocks, p: &Place, group: Id) -> (usize, usize) {
        let k = longest(&p.xf);
        let made = self.made.entry(p.block.clone()).or_default();
        // curves are drawn as fine as their size needs, so a copy at a very different scale gets a definition of its own
        let (k, def) = match made.iter().find(|(have, _)| (0.25..=4.0).contains(&(k / have))) {
            Some(d) => *d,
            None => {
                let id = m.new_id();
                let name = match p.block.trim_start_matches('*').trim() {
                    "" => "Block".to_string(),
                    n => n.to_string(),
                };
                m.definitions.insert(id, crate::model::Definition { name, model: std::sync::Arc::new(part(blocks, &p.block, k)), ..Default::default() });
                made.push((k, id));
                (k, id)
            }
        };
        let (name, faces, edges) = {
            let d = &m.definitions[&def];
            (d.name.clone(), d.model.faces.len(), d.model.edges.len())
        };
        let id = m.new_id();
        let transform = p.xf * DMat4::from_scale(DVec3::splat(1.0 / k));
        m.instances.insert(id, crate::model::Instance { parent: Some(group), def, name, transform, tag: m.groups[&group].tag.clone(), hidden: false, attrs: Default::default() });
        (faces, edges)
    }
}

/// How much a transform stretches along its longest axis.
fn longest(t: &DMat4) -> f64 {
    t.x_axis.truncate().length().max(t.y_axis.truncate().length()).max(t.z_axis.truncate().length())
}

/// A block as a component's model, `k` times its own units, its base point at the origin. Outlines stay lines (as
/// CAD draws them): filled, a chair would fight the floor it lies flat on. 3D faces are faces.
fn part(blocks: &Blocks, block: &str, k: f64) -> Model {
    let mut def = Model::default();
    let Some((base, ents)) = blocks.named.get(block) else { return def };
    let (mut drawn, mut nested, mut skipped) = (vec![], vec![], 0);
    let t = DMat4::from_scale(DVec3::splat(k)) * DMat4::from_translation(-*base);
    for e in ents {
        crate::deadline::poll();
        shapes(e, blocks, t, "0", 1, &mut drawn, &mut nested, &mut skipped);
    }
    let mut by_layer: std::collections::BTreeMap<String, Vec<Shape>> = Default::default();
    for (l, s) in drawn {
        if matches!(s, Shape::Face(_) | Shape::Loop(_) | Shape::Path(_)) {
            by_layer.entry(l).or_default().push(s);
        }
    }
    let one = by_layer.len() == 1;
    for (layer, list) in by_layer {
        let g = def.begin_group(layer.clone());
        let mut b = Bulk::new(g);
        for s in list {
            match s {
                Shape::Face(p) => b.face(&mut def, &p),
                Shape::Loop(mut p) => {
                    p.extend(p.first().copied());
                    b.path(&mut def, &p);
                }
                Shape::Path(p) => b.path(&mut def, &p),
                _ => {}
            }
        }
        def.active_group = None;
        if one || layer == "0" {
            // on the layer it is placed on: straight in the component, not in a group inside it
            let inside = |x: &mut Option<Id>| {
                if *x == Some(g) {
                    *x = None;
                }
            };
            def.vertices.values_mut().for_each(|v| inside(&mut v.group));
            def.edges.values_mut().for_each(|e| inside(&mut e.group));
            def.faces.values_mut().for_each(|f| inside(&mut f.group));
            def.groups.remove(&g);
        } else {
            def.set_tag(&[g], Some(layer)).ok();
        }
    }
    def
}

/// The shapes one entity draws (in its own coordinates; INSERTs are expanded, and the ones that can be components
/// noted in `places`).
#[allow(clippy::too_many_arguments)]
fn shapes(e: &Ent, blocks: &Blocks, t: DMat4, layer: &str, depth: usize, out: &mut Vec<(String, Shape)>, places: &mut Vec<Place>, skipped: &mut usize) {
    if depth > 0 {
        EXPANDED.with(|e| e.set(true));
    }
    if spent(1, out.len()) {
        return;
    }
    // entities on layer 0 inside a block take the block reference's layer
    let lay = match e.layer().as_str() {
        "0" if depth > 0 => layer.to_string(),
        l => l.to_string(),
    };
    let xf = |pts: Vec<DVec3>, o: DMat4| -> Vec<DVec3> { pts.into_iter().map(|p| t.transform_point3(o.transform_point3(p))).collect() };
    let o = ocs(DVec3::new(e.f(210).unwrap_or(0.0), e.f(220).unwrap_or(0.0), e.f(230).unwrap_or(1.0)));
    // the curve tolerance in this entity's own units (blocks may be scaled)
    let k = longest(&t);
    let tol = if k > 1e-12 { CURVE_TOLERANCE / k } else { 0.0 };
    match e.kind.as_str() {
        "LINE" => out.push((lay, Shape::Path(xf(vec![e.p(10), e.p(11)], DMat4::IDENTITY)))),
        "3DFACE" => {
            let mut c = vec![e.p(10), e.p(11), e.p(12), e.p(13)];
            if c[3].distance(c[2]) < 1e-9 {
                c.pop();
            }
            out.push((lay, Shape::Face(xf(c, DMat4::IDENTITY))));
        }
        "CIRCLE" => {
            let mut pts = arc(e.p(10), e.f(40).unwrap_or(0.0), 0.0, 360.0, tol);
            pts.pop();
            out.push((lay, Shape::Loop(xf(pts, o))));
        }
        "ARC" => out.push((lay, Shape::Path(xf(arc(e.p(10), e.f(40).unwrap_or(0.0), e.f(50).unwrap_or(0.0), e.f(51).unwrap_or(360.0), tol), o)))),
        "LWPOLYLINE" => {
            let z = e.f(38).unwrap_or(0.0);
            let mut pts: Vec<(DVec3, f64)> = vec![];
            let mut x = None;
            for (c, v) in &e.codes {
                let v = v.trim().parse::<f64>().unwrap_or(0.0);
                match c {
                    10 => x = Some(v),
                    20 => {
                        if let Some(xx) = x.take() {
                            pts.push((DVec3::new(xx, v, z), 0.0));
                        }
                    }
                    42 => {
                        if let Some(last) = pts.last_mut() {
                            last.1 = v;
                        }
                    }
                    _ => {}
                }
            }
            let closed = e.i(70) & 1 == 1;
            let line = xf(bulged(&pts, closed, tol), o);
            out.push((lay, if closed { Shape::Loop(line) } else { Shape::Path(line) }));
        }
        "POLYLINE" => {
            let flags = e.i(70);
            let vs: Vec<Ent> = e.verts.iter().map(|codes| Ent { kind: "VERTEX".into(), codes: codes.clone(), verts: vec![] }).collect();
            if flags & 64 != 0 {
                // polyface mesh: point vertices, then faces that index them (1-based, negative = hidden edge)
                let points: Vec<DVec3> = vs.iter().filter(|v| v.i(70) & 64 != 0 || v.i(70) & 192 == 192).map(|v| v.p(10)).collect();
                for v in vs.iter().filter(|v| v.i(70) & 128 != 0 && v.i(70) & 64 == 0) {
                    let idx: Vec<usize> = [71, 72, 73, 74].iter().map(|c| v.i(*c).unsigned_abs() as usize).filter(|i| *i > 0).collect();
                    let c: Vec<DVec3> = idx.iter().filter_map(|i| points.get(i - 1).copied()).collect();
                    if c.len() >= 3 {
                        out.push((lay.clone(), Shape::Face(xf(c, DMat4::IDENTITY))));
                    }
                }
            } else if flags & 16 != 0 {
                *skipped += 1; // polygon meshes (M×N grids) aren't read yet
            } else {
                let three_d = flags & 8 != 0;
                let pts: Vec<(DVec3, f64)> = vs.iter().map(|v| (v.p(10), v.f(42).unwrap_or(0.0))).collect();
                let closed = flags & 1 == 1;
                let line = xf(bulged(&pts, closed, tol), if three_d { DMat4::IDENTITY } else { o });
                out.push((lay, if closed { Shape::Loop(line) } else { Shape::Path(line) }));
            }
        }
        "INSERT" => {
            let name = e.s(2).unwrap_or("").to_string();
            let Some((base, ents)) = blocks.named.get(&name) else {
                *skipped += 1;
                return;
            };
            if depth > 8 {
                *skipped += 1;
                return;
            }
            let at = e.p(10);
            let s = DVec3::new(e.f(41).unwrap_or(1.0), e.f(42).unwrap_or(1.0), e.f(43).unwrap_or(1.0));
            let rot = e.f(50).unwrap_or(0.0).to_radians();
            // rows and columns (MINSERT)
            let (cols, rows) = (e.i(70).max(1) as usize, e.i(71).max(1) as usize);
            let (dx, dy) = (e.f(44).unwrap_or(0.0), e.f(45).unwrap_or(0.0));
            for r in 0..rows.min(100) {
                for c in 0..cols.min(100) {
                    let place = o * DMat4::from_translation(at) * DMat4::from_rotation_z(rot) * DMat4::from_translation(DVec3::new(c as f64 * dx, r as f64 * dy, 0.0)) * DMat4::from_scale(s);
                    if spent(ents.len() + 1, out.len()) {
                        return;
                    }
                    let xf = t * place;
                    let (start, inner) = (out.len(), places.len());
                    for be in ents {
                        shapes(be, blocks, xf * DMat4::from_translation(-*base), &lay, depth + 1, out, places, skipped);
                    }
                    // a component needs a transform that can be undone (a block squashed flat has none)
                    let k = longest(&xf);
                    if xf.is_finite() && k > 1e-12 && xf.determinant().abs() > 1e-9 * k.powi(3) {
                        if let Some(one) = part_layer(&out[start..], blocks.repeated.contains(&name)) {
                            // the blocks inside it are part of it
                            places.truncate(inner);
                            places.push(Place { block: name.clone(), mixed: one.is_none(), layer: one.unwrap_or_else(|| lay.clone()), range: start..out.len(), xf });
                        }
                    }
                }
            }
        }
        // the text a block placed here carries (a door's number, a room's name), unless it is marked invisible
        "ATTRIB" if e.i(70) & 1 == 1 => {}
        "TEXT" | "MTEXT" | "ATTRIB" => {
            let raw = if e.kind == "MTEXT" {
                // long MTEXT comes in 250-character pieces (code 3), then the rest (code 1)
                let mut r: String = e.codes.iter().filter(|(c, _)| *c == 3).map(|(_, v)| v.as_str()).collect();
                r += e.s(1).unwrap_or("");
                r
            } else {
                e.s(1).unwrap_or("").to_string()
            };
            let text = plain_text(&raw);
            if text.is_empty() {
                return;
            }
            // TEXT: aligned text is placed by its second point; MTEXT is in world coordinates
            let up = e.i(if e.kind == "ATTRIB" { 74 } else { 73 });
            let aligned = e.kind != "MTEXT" && (e.i(72) != 0 || up != 0) && e.f(11).is_some();
            // (text fitted between two points starts at the first)
            let at = if aligned && !(matches!(e.i(72), 3 | 5) && up == 0) { e.p(11) } else { e.p(10) };
            let at = xf(vec![at], if e.kind == "MTEXT" { DMat4::IDENTITY } else { o })[0];
            let lie = text_lie(e, t, o);
            let mut text: String = text.chars().take(MAX_NOTE).collect();
            if let Some((w, h)) = e.f(41).zip(e.f(40)).filter(|(w, h)| e.kind == "MTEXT" && *w > 0.0 && *h > 0.0) {
                text = wrapped(&text, w / h);
            }
            out.push((lay, Shape::Text(at, text, lie)));
        }
        "DIMENSION" => {
            // linear dimensions (rotated/horizontal/vertical, and aligned), from their definition points
            let kind = e.i(70) & 7;
            let (a, b, d) = (e.p(13), e.p(14), e.p(10));
            let dir = if kind == 1 {
                (b - a).normalize_or_zero()
            } else if kind == 0 {
                let r = e.f(50).unwrap_or(0.0).to_radians();
                DVec3::new(r.cos(), r.sin(), 0.0)
            } else {
                // angles, radii, diameters: a label at the text, leading to what's measured
                let user = e.s(1).map(|t| plain_text(t).replace('\n', " ")).filter(|t| !t.is_empty() && t != "<>");
                let at = xf(vec![e.p(11)], DMat4::IDENTITY)[0];
                let w = |pts: Vec<DVec3>| xf(pts, DMat4::IDENTITY);
                let m = match kind {
                    3 | 4 => {
                        let q = w(vec![e.p(10), e.p(15)]);
                        let len = q[0].distance(q[1]);
                        Some((q[1], if kind == 3 { Measured::Diameter(len) } else { Measured::Radius(len) }))
                    }
                    2 | 5 => {
                        // two lines (13-14 and 15-10), or a vertex (15) and two points (13, 14)
                        let (v1, v2) = if kind == 5 {
                            (e.p(13) - e.p(15), e.p(14) - e.p(15))
                        } else {
                            (e.p(14) - e.p(13), e.p(10) - e.p(15))
                        };
                        let ang = v1.angle_between(v2).to_degrees();
                        let ang = if kind == 2 && ang > 90.0 && e.f(42).is_some_and(|x| x.to_degrees() < 90.0) { 180.0 - ang } else { ang };
                        let tip = w(vec![if kind == 5 { e.p(15) } else { e.p(16) }])[0];
                        ang.is_finite().then_some((tip, Measured::Angle(ang)))
                    }
                    _ => None,
                };
                match m {
                    Some((leader, value)) => out.push((lay, Shape::Measure { at, leader, value, text: user })),
                    None => *skipped += 1,
                }
                return;
            };
            if dir == DVec3::ZERO || a.distance(b) < 1e-12 {
                *skipped += 1;
                return;
            }
            let b2 = a + dir * (b - a).dot(dir);
            let off = (d - a) - dir * (d - a).dot(dir);
            let w = xf(vec![a, b2, a + off], DMat4::IDENTITY);
            out.push((lay, Shape::Dim(w[0], w[1], w[2] - w[0])));
        }
        "SPLINE" => {
            let deg = e.i(71).max(1) as usize;
            let knots: Vec<f64> = e.codes.iter().filter(|(c, _)| *c == 40).filter_map(|(_, v)| v.trim().parse().ok()).collect();
            let weights: Vec<f64> = e.codes.iter().filter(|(c, _)| *c == 41).filter_map(|(_, v)| v.trim().parse().ok()).collect();
            let ctrl = triples(&e.codes, 10);
            let pts = if ctrl.len() > deg && knots.len() == ctrl.len() + deg + 1 {
                spline_curve(&ctrl, &weights, &knots, deg, 12)
            } else {
                through(&triples(&e.codes, 11), 12)
            };
            if pts.len() < 2 {
                *skipped += 1;
                return;
            }
            let line = xf(pts, DMat4::IDENTITY);
            let closed = e.i(70) & 1 == 1 && line.len() > 2;
            out.push((lay, if closed { Shape::Loop(line[..line.len() - 1].to_vec()) } else { Shape::Path(line) }));
        }
        "ELLIPSE" => {
            let n = DVec3::new(e.f(210).unwrap_or(0.0), e.f(220).unwrap_or(0.0), e.f(230).unwrap_or(1.0)).normalize_or(DVec3::Z);
            let major = e.p(11);
            let minor = n.cross(major) * e.f(40).unwrap_or(1.0);
            let (pts, full) = ellipse_pts(e.p(10), major, minor, e.f(41).unwrap_or(0.0), e.f(42).unwrap_or(std::f64::consts::TAU), tol);
            let line = xf(pts, DMat4::IDENTITY);
            out.push((lay, if full { Shape::Loop(line) } else { Shape::Path(line) }));
        }
        "HATCH" => match hatch_loops(e, tol) {
            Some(loops) if !loops.is_empty() => {
                // boundaries are in the hatch's own (OCS) plane, at its elevation
                let z = e.f(30).unwrap_or(0.0);
                let loops = loops.into_iter().map(|l| xf(l.into_iter().map(|p| DVec3::new(p.x, p.y, z)).collect(), o)).collect();
                out.push((lay, Shape::Hatch(loops)));
            }
            _ => *skipped += 1,
        },
        "POINT" | "ATTDEF" | "VIEWPORT" | "SOLID" | "LEADER" | "MLEADER" | "IMAGE" | "WIPEOUT" => *skipped += 1,
        _ => *skipped += 1,
    }
}

/// Meters per drawing unit from $INSUNITS (or the units asked for).
fn unit_scale(code: i64) -> Option<(f64, &'static str)> {
    Some(match code {
        1 => (0.0254, "in"),
        2 => (0.3048, "ft"),
        4 => (0.001, "mm"),
        5 => (0.01, "cm"),
        6 => (1.0, "m"),
        _ => return None,
    })
}

pub fn named_units(u: &str) -> Option<(f64, &'static str)> {
    Some(match u.to_ascii_lowercase().as_str() {
        "in" | "inch" | "inches" => (0.0254, "in"),
        "ft" | "feet" | "foot" => (0.3048, "ft"),
        "mm" => (0.001, "mm"),
        "cm" => (0.01, "cm"),
        "m" | "meters" => (1.0, "m"),
        _ => return None,
    })
}

/// Import DXF text into its own group (a group per layer inside it).
pub fn import(m: &mut Model, text: &str, name: &str, units: Option<&str>, at: DVec3) -> Result<DxfResult> {
    import_pairs(m, pairs(text)?, name, units, at)
}

/// Import a DXF file's bytes, text or binary.
pub fn import_bytes(m: &mut Model, bytes: &[u8], name: &str, units: Option<&str>, at: DVec3) -> Result<DxfResult> {
    let ps = if bytes.starts_with(BINARY) { binary_pairs(bytes)? } else { pairs(&String::from_utf8_lossy(bytes))? };
    import_pairs(m, ps, name, units, at)
}

fn import_pairs(m: &mut Model, ps: Vec<(i32, String)>, name: &str, units: Option<&str>, at: DVec3) -> Result<DxfResult> {
    let r = import_inner(m, ps, name, units, at);
    // never leave the clock or the stop flag set for other callers of the builders
    IMPORT_STARTED.with(|s| s.set(None));
    STOPPED.with(|s| s.set(false));
    STARTED.with(|s| s.set(None));
    r
}

fn import_inner(m: &mut Model, ps: Vec<(i32, String)>, name: &str, units: Option<&str>, at: DVec3) -> Result<DxfResult> {
    // sections
    let mut header: Vec<(i32, String)> = vec![];
    let mut tables: Vec<(i32, String)> = vec![];
    let mut blocks_raw: Vec<(i32, String)> = vec![];
    let mut ents_raw: Vec<(i32, String)> = vec![];
    let mut i = 0;
    while i < ps.len() {
        crate::deadline::poll();
        if ps[i].0 == 0 && ps[i].1.trim() == "SECTION" && i + 1 < ps.len() && ps[i + 1].0 == 2 {
            let which = ps[i + 1].1.trim().to_string();
            let start = i + 2;
            let mut j = start;
            while j < ps.len() && !(ps[j].0 == 0 && ps[j].1.trim() == "ENDSEC") {
                j += 1;
            }
            let body = ps[start..j].to_vec();
            match which.as_str() {
                "HEADER" => header = body,
                "TABLES" => tables = body,
                "BLOCKS" => blocks_raw = body,
                "ENTITIES" => ents_raw = body,
                _ => {}
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    if ents_raw.is_empty() {
        bail!("no drawing in that DXF (its ENTITIES section is empty or missing)");
    }
    // units: asked for, else the header's, else millimeters
    let ins = header.iter().position(|(c, v)| *c == 9 && v.trim() == "$INSUNITS").and_then(|k| header.get(k + 1)).and_then(|(_, v)| v.trim().parse::<i64>().ok());
    let (scale, unit) = match units.and_then(named_units) {
        Some(u) => u,
        None => ins.and_then(unit_scale).unwrap_or((0.001, "mm")),
    };
    // blocks: name → (base point, entities)
    let mut blocks = Blocks::default();
    let mut cur: Option<(String, DVec3, Vec<(i32, String)>)> = None;
    for (k, (c, v)) in blocks_raw.iter().enumerate() {
        if *c == 0 && v.trim() == "BLOCK" {
            // the block's header codes run until its first entity
            let mut name = String::new();
            let mut base = DVec3::ZERO;
            for (cc, vv) in blocks_raw[k + 1..].iter().take_while(|(cc, _)| *cc != 0) {
                match cc {
                    2 => name = vv.trim().to_string(),
                    10 => base.x = vv.trim().parse().unwrap_or(0.0),
                    20 => base.y = vv.trim().parse().unwrap_or(0.0),
                    30 => base.z = vv.trim().parse().unwrap_or(0.0),
                    _ => {}
                }
            }
            cur = Some((name, base, vec![]));
        } else if *c == 0 && v.trim() == "ENDBLK" {
            if let Some((name, base, body)) = cur.take() {
                // drop the BLOCK header pairs (before the first entity)
                let first = body.iter().position(|(cc, _)| *cc == 0).unwrap_or(body.len());
                blocks.named.insert(name, (base, entities(&body[first..])));
            }
        } else if let Some((_, _, body)) = cur.as_mut() {
            body.push((*c, v.clone()));
        }
    }
    let t = DMat4::from_translation(at) * DMat4::from_scale(DVec3::splat(scale));
    let ents = entities(&ents_raw);
    {
        let mut seen = std::collections::HashSet::new();
        for e in blocks.named.values().flat_map(|(_, b)| b).chain(&ents).filter(|e| e.kind == "INSERT") {
            let name = e.s(2).unwrap_or("").to_string();
            if e.i(70) > 1 || e.i(71) > 1 || !seen.insert(name.clone()) {
                blocks.repeated.insert(name);
            }
        }
    }
    let mut shapes_out = vec![];
    let mut places: Vec<Place> = vec![];
    let mut skipped = 0;
    VISITS.with(|v| v.set(0));
    OVER.with(|o| o.set(false));
    EXPANDED.with(|e| e.set(false));
    STARTED.with(|s| s.set(Some(crate::clock::Instant::now())));
    IMPORT_STARTED.with(|s| s.set(Some(crate::clock::Instant::now())));
    STOPPED.with(|s| s.set(false));
    WORK.with(|w| w.set(0));
    for e in &ents {
        crate::deadline::poll();
        shapes(e, &blocks, t, "0", 0, &mut shapes_out, &mut places, &mut skipped);
        if OVER.with(|o| o.get()) {
            break;
        }
    }
    STARTED.with(|s| s.set(None));
    if OVER.with(|o| o.replace(false)) {
        if EXPANDED.with(|e| e.get()) {
            bail!("that DXF's block references expand to more than {MAX_SHAPES} shapes (or took over {MAX_SECONDS} seconds to expand), so none of it was imported. Explode or simplify the repeated blocks and try again");
        }
        bail!("that DXF has more than {MAX_SHAPES} drawn entities, so none of it was imported. Import a smaller part of the drawing");
    }
    if shapes_out.is_empty() {
        bail!("nothing SketchCraft can draw in that DXF ({skipped} text, hatch or other items skipped)");
    }
    let table = layer_table(&tables);
    let look_of = |layer: &str| table.get(&layer.to_lowercase()).cloned().unwrap_or_default();
    let hidden: std::collections::HashSet<String> = {
        let names: std::collections::HashSet<&String> = shapes_out.iter().map(|(l, _)| l).collect();
        names.into_iter().filter(|l| look_of(l).hidden).cloned().collect()
    };
    // A block that draws on several layers is hidden with the layer it is placed on only when that is frozen. When it is
    // just off, what the block has on other layers still shows, so that one stays loose.
    places.retain(|p| !p.mixed || !hidden.contains(&p.layer) || look_of(&p.layer).frozen);
    // where the drawing mostly is: percentiles of its points, so a sheet
    // border drawn hundreds of times larger doesn't decide the view
    let focus = {
        let (mut xs, mut ys, mut zs) = (vec![], vec![], vec![]);
        // (what is hidden doesn't count, unless all of it is)
        let all = shapes_out.iter().all(|(l, _)| hidden.contains(l));
        for (_, sh) in shapes_out.iter().filter(|(l, _)| all || !hidden.contains(l)) {
            let pts: &[DVec3] = match sh {
                Shape::Path(p) | Shape::Loop(p) | Shape::Face(p) => p,
                Shape::Hatch(ls) => ls.first().map(|l| l.as_slice()).unwrap_or(&[]),
                _ => &[],
            };
            for q in pts {
                xs.push(q.x);
                ys.push(q.y);
                zs.push(q.z);
            }
        }
        let pick = |v: &mut Vec<f64>| -> (f64, f64) {
            if v.is_empty() {
                return (0.0, 0.0);
            }
            v.sort_by(|a, b| a.total_cmp(b));
            let k = |f: f64| v[((v.len() - 1) as f64 * f).round() as usize];
            (k(0.02), k(0.98))
        };
        let ((x0, x1), (y0, y1), (z0, z1)) = (pick(&mut xs), pick(&mut ys), pick(&mut zs));
        [DVec3::new(x0, y0, z0), DVec3::new(x1, y1, z1)]
    };
    let mut by_layer: std::collections::BTreeMap<String, Vec<Shape>> = Default::default();
    let (mut labels, mut dimensions) = (0, 0);
    let mut hidden_labels = 0;
    // every layer something is drawn on, loose or in a component
    let mut drawn_layers: std::collections::BTreeSet<String> = Default::default();
    // what components draw isn't drawn loose as well, but a wall may still borrow its lines (a window that is a block)
    let mut part_lines: Vec<(String, DVec3, DVec3)> = vec![];
    let mut ranges = places.iter().map(|p| p.range.clone()).peekable();
    for (i, (l, s)) in shapes_out.into_iter().enumerate() {
        while ranges.peek().is_some_and(|r| r.end <= i) {
            ranges.next();
        }
        let in_part = ranges.peek().is_some_and(|r| r.contains(&i));
        if !matches!(s, Shape::Text(..) | Shape::Dim(..) | Shape::Measure { .. }) && !drawn_layers.contains(&l) {
            drawn_layers.insert(l.clone());
        }
        match s {
            // labels and dimensions can't be tagged, so one on a hidden layer is left out rather than shown
            Shape::Text(..) | Shape::Dim(..) | Shape::Measure { .. } if hidden.contains(&l) => hidden_labels += 1,
            Shape::Text(at, text, flat) => {
                let id = m.new_id();
                m.annotations.push(crate::model::Annotation::Text { id, at, text, leader: None, flat });
                labels += 1;
            }
            Shape::Dim(a, b, offset) => {
                let id = m.new_id();
                m.annotations.push(crate::model::Annotation::dimension(id, a, b, offset));
                dimensions += 1;
            }
            Shape::Measure { at, leader, value, text } => {
                // in the drawing's own units
                let len = |x: f64| {
                    let v = x / scale;
                    let s = if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.2}") };
                    format!("{s} {unit}")
                };
                let text = text.unwrap_or_else(|| match value {
                    Measured::Radius(r) => format!("R {}", len(r)),
                    Measured::Diameter(d) => format!("\u{2300} {}", len(d)),
                    Measured::Angle(a) => format!("{a:.1}\u{b0}").replace(".0\u{b0}", "\u{b0}"),
                });
                let id = m.new_id();
                m.annotations.push(crate::model::Annotation::Text { id, at, text, leader: Some(leader), flat: None });
                dimensions += 1;
            }
            s if in_part => {
                if let Shape::Path(p) = s {
                    if p.len() == 2 && !hidden.contains(&l) {
                        part_lines.push((l, p[0], p[1]));
                    }
                }
            }
            s => by_layer.entry(l).or_default().push(s),
        }
    }
    let mut placed: HashMap<String, Vec<Place>> = HashMap::new();
    for p in places {
        by_layer.entry(p.layer.clone()).or_default();
        drawn_layers.insert(p.layer.clone());
        placed.entry(p.layer.clone()).or_default().push(p);
    }
    let mut parts = Parts::default();
    let mut placements = 0;
    let outer = m.begin_group(name.to_string());
    let mut faces = 0;
    let layers = drawn_layers.len();
    for layer in drawn_layers.iter().filter(|l| *l != "0" || hidden.contains(*l)) {
        // a tag the model already has keeps its own look
        if m.tags.contains_key(layer) {
            continue;
        }
        let look = look_of(layer);
        m.tags.insert(layer.clone(), !look.hidden);
        if let Some(c) = look.color {
            m.tag_colors.insert(layer.clone(), c);
        }
        if look.weight.is_some() || look.line.is_some() {
            let style = crate::drafting::TagStyle { weight_mm: look.weight.unwrap_or(0.0), line: look.line.unwrap_or("").into(), ..Default::default() };
            m.drafting.tag_styles.insert(layer.clone(), crate::drafting::Keep::Known(style));
        }
    }
    // straight lines, by layer: a wall layer borrows the ones that join two of
    // its own points (the wall drawn on through a window on another layer)
    let lines: Vec<(String, DVec3, DVec3)> = by_layer
        .iter()
        .filter(|(l, _)| !hidden.contains(*l))
        .flat_map(|(l, ss)| ss.iter().filter_map(move |s| if let Shape::Path(p) = s { (p.len() == 2).then(|| (l.clone(), p[0], p[1])) } else { None }))
        .chain(part_lines)
        .collect();
    let mut bulks: Vec<Bulk> = vec![];
    // hatches wait until every layer's own faces exist (bulk index, loops)
    let mut hatches: Vec<(usize, Vec<Vec<DVec3>>)> = vec![];
    let mut edges = 0;
    VISITS.with(|v| v.set(0));
    for (layer, shapes) in by_layer {
        let g = m.begin_group(layer.clone());
        if let Some(g) = m.groups.get_mut(&g) {
            g.drawing = true;
        }
        let mut b = Bulk::new(g);
        b.walls = wallish(&layer);
        b.hidden = hidden.contains(&layer);
        for s in shapes {
            match s {
                // 3D faces go in as they are
                Shape::Face(p) => b.face(m, &p),
                // outlines and lines: edges; faces are found among them below
                Shape::Loop(mut p) => {
                    if let Some(first) = p.first().copied() {
                        p.push(first);
                    }
                    b.path(m, &p);
                }
                Shape::Path(p) => b.path(m, &p),
                Shape::Text(..) | Shape::Dim(..) | Shape::Measure { .. } => {}
                Shape::Hatch(h) => hatches.push((bulks.len(), h)),
            }
        }
        if b.walls {
            // at most MAX_BORROWED (a real wall has hundreds): the pairing below is quadratic in them
            let mut borrowed: Vec<(DVec3, DVec3)> = vec![];
            if !tick(lines.len()) {
                borrowed = lines.iter().filter(|(l, p, q)| *l != layer && b.has(*p) && b.has(*q)).map(|(_, p, q)| (*p, *q)).take(MAX_BORROWED).collect();
            }
            for (p, q) in &borrowed {
                b.path(m, &[*p, *q]);
            }
            // two of them side by side, a wall's thickness apart: a window.
            // Close its ends, so it's a piece of its own (raise_walls leaves an opening)
            for w in window_pairs(&borrowed) {
                b.path(m, &[w[0], w[3]]);
                b.path(m, &[w[1], w[2]]);
                b.windows.push(w);
            }
        }
        faces += b.faces + b.find_faces(m);
        mark_windows(m, &b);
        m.active_group = Some(outer);
        if layer != "0" || b.hidden {
            m.set_tag(&[g], Some(layer.clone())).ok();
        }
        for p in placed.remove(&layer).unwrap_or_default() {
            if tick(16) {
                break;
            }
            let (f, e) = parts.place(m, &blocks, &p, g);
            faces += f;
            edges += e;
            placements += 1;
        }
        bulks.push(b);
    }
    faces += add_hatches(m, &mut bulks, hatches);
    edges += bulks.iter().map(|b| b.edges.len()).sum::<usize>();
    edges += cut_across_layers(m, &mut bulks);
    m.active_group = m.groups.get(&outer).and_then(|g| g.parent);
    // (a definition cut short by the expansion's own limit would be half a block)
    if late() || OVER.with(|o| o.replace(false)) {
        IMPORT_STARTED.with(|s| s.set(None));
        STOPPED.with(|s| s.set(false));
        bail!("that DXF took more than {MAX_IMPORT_SECONDS} seconds to build, or would make more than {MAX_EDGES} edges or {MAX_FACES} faces (crossing lines make a face for every cell), so none of it was imported. Try a smaller part of the drawing");
    }
    IMPORT_STARTED.with(|s| s.set(None));
    Ok(DxfResult { group: outer, layers, faces, edges, units: unit.into(), skipped, labels, dimensions, focus, hidden_layers: drawn_layers.iter().filter(|l| hidden.contains(*l)).count(), hidden_labels, components: parts.made.values().map(Vec::len).sum(), placements })
}

/// Most lines a wall layer may borrow from other layers (window detection is quadratic in them).
const MAX_BORROWED: usize = 5_000;

/// The material that marks a window's piece of a wall band on a plan.
pub const WINDOW: &str = "Window opening";

/// Pairs of lines side by side (parallel, the same length, ends level, 1 cm
/// to 60 cm apart): a window drawn through a wall. Each as its four corners
/// (first line, then the second back), closest pairs first, each line once.
fn window_pairs(lines: &[(DVec3, DVec3)]) -> Vec<[DVec3; 4]> {
    let mut cands = vec![];
    for i in 0..lines.len() {
        crate::deadline::poll();
        if tick(lines.len() - i) {
            return vec![];
        }
        for j in i + 1..lines.len() {
            crate::deadline::poll();
            let (p, q) = lines[i];
            let (mut r, mut t) = lines[j];
            let (di, dj) = (q - p, t - r);
            let (li, lj) = (di.length(), dj.length());
            if li < 0.1 || lj < 0.1 || (li - lj).abs() > 0.02 + 0.02 * li {
                continue;
            }
            let u = di / li;
            if (dj / lj).dot(u).abs() < 0.995 {
                continue;
            }
            if dj.dot(u) < 0.0 {
                std::mem::swap(&mut r, &mut t);
            }
            let o = r - p;
            let along = o.dot(u);
            let gap = (o - u * along).length();
            if along.abs() > 0.05 || ((t - q).dot(u)).abs() > 0.05 || !(0.01..=0.6).contains(&gap) {
                continue;
            }
            cands.push((gap, i, j, [p, q, t, r]));
        }
    }
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used = std::collections::HashSet::new();
    let mut out = vec![];
    for (_, i, j, quad) in cands {
        crate::deadline::poll();
        if used.insert(i) && used.insert(j) {
            out.push(quad);
        } 
    }
    out
}

/// Give the faces that fill a found window the window material.
fn mark_windows(m: &mut Model, b: &Bulk) {
    if b.windows.is_empty() {
        return;
    }
    let area = |l: &[DVec3]| l.iter().zip(l.iter().cycle().skip(1)).map(|(a, b)| a.truncate().perp_dot(b.truncate())).sum::<f64>().abs() / 2.0;
    let inside = |p: DVec3, l: &[DVec3]| {
        let mut c = false;
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                c = !c;
            }
        }
        c
    };
    let mut hits = vec![];
    for (id, f) in &m.faces {
        crate::deadline::poll();
        if f.group != Some(b.group) || !f.holes.is_empty() {
            continue;
        }
        let pts: Vec<DVec3> = f.outer.iter().map(|v| m.p(*v)).collect();
        let c = pts.iter().copied().sum::<DVec3>() / pts.len() as f64;
        let a = area(&pts);
        if b.windows.iter().any(|w| inside(c, w) && (a - area(w)).abs() < 0.05 * area(w)) {
            hits.push(*id);
        }
    }
    if hits.is_empty() {
        return;
    }
    m.materials.entry(WINDOW.into()).or_insert(crate::model::Material { color: [0.62, 0.78, 0.92], ..Default::default() });
    for id in hits {
        crate::deadline::poll();
        if let Some(f) = m.faces.get_mut(&id) {
            f.material = Some(WINDOW.into());
        }
    }
}

/// Hatches as faces: each set of loops is outlines with islands as holes.
/// A region that's already a face on some layer (wall poché over a wall
/// band) isn't made twice. Returns the faces made.
fn add_hatches(m: &mut Model, bulks: &mut [Bulk], hatches: Vec<(usize, Vec<Vec<DVec3>>)>) -> usize {
    use glam::DVec2;
    let area = |l: &[DVec3]| l.iter().zip(l.iter().cycle().skip(1)).map(|(a, b)| a.truncate().perp_dot(b.truncate())).sum::<f64>() / 2.0;
    let sig = |l: &[DVec3]| -> (i64, i64, i64, i64, i64, i64) {
        let lo = l.iter().fold(DVec3::splat(f64::MAX), |a, p| a.min(*p));
        let hi = l.iter().fold(DVec3::splat(f64::MIN), |a, p| a.max(*p));
        let q = |x: f64| (x / 1e-5).round() as i64;
        (q(lo.x), q(lo.y), q(hi.x), q(hi.y), q(lo.z), q(area(l).abs()))
    };
    let unseen: std::collections::HashSet<Id> = bulks.iter().filter(|b| b.hidden).map(|b| b.group).collect();
    let existing: std::collections::HashSet<_> = m.faces.values().filter(|f| f.group.is_none_or(|g| !unseen.contains(&g))).map(|f| sig(&f.outer.iter().map(|v| m.p(*v)).collect::<Vec<_>>())).collect();
    let inside = |p: DVec2, l: &[DVec3]| {
        let mut c = false;
        for i in 0..l.len() {
            let (a, b) = (l[i].truncate(), l[(i + 1) % l.len()].truncate());
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                c = !c;
            }
        }
        c
    };
    let mut made = 0;
    for (bi, mut loops) in hatches {
        crate::deadline::poll();
        let Some(b) = bulks.get_mut(bi) else { continue };
        loops.retain(|l| l.len() >= 3 && area(l).abs() > 1e-10);
        loops.sort_by(|x, y| area(y).abs().total_cmp(&area(x).abs()));
        // outlines and the islands inside them
        let mut regions: Vec<(Vec<DVec3>, Vec<Vec<DVec3>>)> = vec![];
        for l in loops {
            let probe = l[0].truncate();
            // every region tested costs its outline and islands: counted against the deadline
            let mut over = false;
            let found = regions.iter_mut().find(|(o, hs)| {
                if over || tick(o.len() + hs.iter().map(|h| h.len()).sum::<usize>() + 1) {
                    over = true;
                    return false;
                }
                inside(probe, o) && !hs.iter().any(|h| inside(probe, h))
            });
            if over {
                return made;
            }
            match found {
                Some((_, hs)) => hs.push(l),
                None => regions.push((l, vec![])),
            }
        }
        for (mut outer, mut holes) in regions {
            if existing.contains(&sig(&outer)) {
                continue;
            }
            let n = crate::geom::newell(&outer);
            if n == DVec3::ZERO {
                continue;
            }
            // face up when flat; holes the other way round
            if n.z < 0.0 {
                outer.reverse();
            }
            let up = crate::geom::newell(&outer);
            for h in &mut holes {
                if crate::geom::newell(h).dot(up) > 0.0 {
                    h.reverse();
                }
            }
            let ring = |b: &mut Bulk, m: &mut Model, l: &[DVec3]| -> Vec<Id> {
                let mut ids: Vec<Id> = l.iter().map(|p| b.vertex(m, *p)).collect();
                ids.dedup();
                if ids.len() > 1 && ids.first() == ids.last() {
                    ids.pop();
                }
                for i in 0..ids.len() {
                    b.edge(m, ids[i], ids[(i + 1) % ids.len()]);
                }
                ids
            };
            let o = ring(b, m, &outer);
            if o.len() < 3 {
                continue;
            }
            let hs: Vec<Vec<Id>> = holes.iter().map(|h| ring(b, m, h)).filter(|h| h.len() >= 3).collect();
            let id = m.new_id();
            m.faces.insert(id, crate::model::Face { outer: o, holes: hs, group: Some(b.group), ..Default::default() });
            made += 1;
        }
    }
    made
}

/// Layers are separate groups, so a sheet border on one layer would fill as a
/// solid face under the shapes drawn on others, and the two would fight for
/// the same plane. Like SketchUp, cut them out: a flat face from one layer
/// that lies inside a flat face of another, on the same level, becomes a hole
/// in it (outermost ones only; a shape inside that shape stays its business).
/// Returns how many edges the holes added.
fn cut_across_layers(m: &mut Model, bulks: &mut [Bulk]) -> usize {
    struct Flat {
        id: Id,
        layer: usize,
        z: f64,
        ring: Vec<glam::DVec2>,
        lo: glam::DVec2,
        hi: glam::DVec2,
        area: f64,
    }
    let mut flats: Vec<Flat> = vec![];
    // one pass over the faces (not one per layer: a drawing can have tens of thousands of layers)
    // (a hidden layer cuts nothing: the hole would show, and not what made it)
    let layer_of: std::collections::HashMap<Id, usize> = bulks.iter().enumerate().filter(|(_, b)| !b.hidden).map(|(li, b)| (b.group, li)).collect();
    {
        for (id, f) in m.faces.iter() {
            crate::deadline::poll();
            if tick(1) {
                return 0;
            }
            let Some(li) = f.group.and_then(|g| layer_of.get(&g).copied()) else { continue };
            if f.outer.len() < 3 {
                continue;
            }
            let pts: Vec<DVec3> = f.outer.iter().map(|v| m.p(*v)).collect();
            let z = pts[0].z;
            if pts.iter().any(|p| (p.z - z).abs() > 1e-6) {
                continue;
            }
            let ring: Vec<glam::DVec2> = pts.iter().map(|p| p.truncate()).collect();
            let lo = ring.iter().fold(glam::DVec2::splat(f64::MAX), |a, p| a.min(*p));
            let hi = ring.iter().fold(glam::DVec2::splat(f64::MIN), |a, p| a.max(*p));
            let area = ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a.perp_dot(*b)).sum::<f64>().abs() / 2.0;
            flats.push(Flat { id: *id, layer: li, z, ring, lo, hi, area });
        }
    }
    flats.sort_by_key(|f| (f.layer, f.id));
    if flats.len() < 2 || flats.len() > 20_000 {
        return 0;
    }
    let inside = |p: glam::DVec2, ring: &[glam::DVec2]| -> bool {
        let mut c = false;
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                c = !c;
            }
        }
        c
    };
    // `inner` lies within `outer` (every corner inside or on it, and smaller)
    let within = |inner: &Flat, outer: &Flat| -> bool {
        (inner.z - outer.z).abs() < 1e-6
            && inner.area < outer.area
            && inner.lo.cmpge(outer.lo - 1e-9).all()
            && inner.hi.cmple(outer.hi + 1e-9).all()
            && {
                // test a point just inside each corner's neighborhood: the centroid of each ear
                let n = inner.ring.len();
                (0..n).all(|i| {
                    let c = (inner.ring[i] * 0.98) + (inner.ring[(i + 1) % n] * 0.01) + (inner.ring[(i + n - 1) % n] * 0.01);
                    inside(c, &outer.ring)
                })
            }
    };
    let mut added = 0;
    // by left edge: a face inside another starts no further left, so a sweep looks only at those
    let mut by_x: Vec<usize> = (0..flats.len()).collect();
    by_x.sort_by(|a, b| flats[*a].lo.x.total_cmp(&flats[*b].lo.x));
    for oi in 0..flats.len() {
        crate::deadline::poll();
        if tick(8) {
            return added;
        }
        let outer = &flats[oi];
        // faces from other layers inside this one
        let first = by_x.partition_point(|&g| flats[g].lo.x < outer.lo.x - 1e-9);
        let mut cands: Vec<usize> = vec![];
        for &gi in &by_x[first..] {
            crate::deadline::poll();
            if flats[gi].lo.x > outer.hi.x + 1e-9 {
                break;
            }
            if tick(1) {
                return added;
            }
            if flats[gi].layer != outer.layer && within(&flats[gi], outer) {
                cands.push(gi);
            }
        }
        cands.sort_unstable();
        if tick(cands.len() * cands.len().min(4096)) {
            return added;
        }
        // only the outermost of them, and not ones already inside a hole of this face
        let holes_now: Vec<Vec<glam::DVec2>> = m.faces[&outer.id].holes.iter().map(|h| h.iter().map(|v| m.p(*v).truncate()).collect()).collect();
        let top: Vec<usize> = cands
            .iter()
            .copied()
            .filter(|&gi| !cands.iter().any(|&hi| hi != gi && within(&flats[gi], &flats[hi])))
            .filter(|&gi| !holes_now.iter().any(|h| inside(flats[gi].ring[0], h)))
            .collect();
        if top.is_empty() {
            continue;
        }
        let normal = crate::geom::newell(&m.faces[&outer.id].outer.iter().map(|v| m.p(*v)).collect::<Vec<_>>());
        let b = &mut bulks[outer.layer];
        let z = outer.z;
        let mut new_holes = vec![];
        for gi in top {
            let mut pts: Vec<DVec3> = flats[gi].ring.iter().map(|p| p.extend(z)).collect();
            // holes run clockwise about the face normal
            if crate::geom::newell(&pts).dot(normal) > 0.0 {
                pts.reverse();
            }
            let ids: Vec<Id> = pts.iter().map(|p| b.vertex(m, *p)).collect();
            for i in 0..ids.len() {
                if b.edge(m, ids[i], ids[(i + 1) % ids.len()]) {
                    added += 1;
                }
            }
            new_holes.push(ids);
        }
        if let Some(f) = m.faces.get_mut(&outer.id) {
            f.holes.extend(new_holes);
        }
    }
    added
}

/// Building a big drawing fast: points welded through a hash (not a search
/// of the whole model), edges made once, and faces found in one pass over
/// each flat level instead of line by line.
struct Bulk {
    group: Id,
    at: HashMap<(i64, i64, i64), Id>,
    edges: std::collections::HashSet<(Id, Id)>,
    /// the model edge made for each pair (to split it later)
    ids: HashMap<(Id, Id), Id>,
    /// edges from outlines and lines (faces are looked for among these)
    loose: Vec<(Id, Id)>,
    faces: usize,
    /// a wall layer: close the bands at openings (see `jambs`)
    walls: bool,
    /// windows found in a wall layer: their four corners
    windows: Vec<[DVec3; 4]>,
    /// its layer is off or frozen in the drawing
    hidden: bool,
}

const Q: f64 = 1e-6;

impl Bulk {
    fn new(group: Id) -> Bulk {
        Bulk { group, at: HashMap::new(), edges: Default::default(), ids: HashMap::new(), loose: vec![], faces: 0, walls: false, windows: vec![], hidden: false }
    }

    fn key(p: DVec3) -> (i64, i64, i64) {
        ((p.x / Q).round() as i64, (p.y / Q).round() as i64, (p.z / Q).round() as i64)
    }

    fn has(&self, p: DVec3) -> bool {
        self.at.contains_key(&Bulk::key(p))
    }

    fn vertex(&mut self, m: &mut Model, p: DVec3) -> Id {
        let k = ((p.x / Q).round() as i64, (p.y / Q).round() as i64, (p.z / Q).round() as i64);
        if let Some(&v) = self.at.get(&k) {
            return v;
        }
        let id = m.new_id();
        m.vertices.insert(id, crate::model::Vertex { p, group: Some(self.group) });
        self.at.insert(k, id);
        id
    }

    fn edge(&mut self, m: &mut Model, a: Id, b: Id) -> bool {
        if a == b || !self.edges.insert((a.min(b), a.max(b))) {
            return false;
        }
        let id = m.new_id();
        m.edges.insert(id, crate::model::Edge { a, b, group: Some(self.group), ..Default::default() });
        self.ids.insert((a.min(b), a.max(b)), id);
        if m.edges.len() > MAX_EDGES {
            stop();
        }
        true
    }

    /// Close wall bands at openings: where two parallel wall lines both stop
    /// (a door or window), a wall's thickness apart and side by side, add the
    /// short line across their ends, so the band between them is a face.
    fn jambs(&mut self, m: &mut Model, es: &[(Id, Id)]) -> Vec<(Id, Id)> {
        const MAX: f64 = 0.6; // meters: thicker than this isn't one wall
        let mut nb: HashMap<Id, Vec<Id>> = HashMap::new();
        for &(a, b) in es {
            nb.entry(a).or_default().push(b);
            nb.entry(b).or_default().push(a);
        }
        // each loose end, and the direction its line runs out of it
        let ends: Vec<(Id, DVec3, DVec3)> = nb
            .iter()
            .filter(|(_, v)| v.len() == 1)
            .map(|(e, v)| {
                let p = m.p(*e);
                (*e, p, (p - m.p(v[0])).normalize_or_zero())
            })
            .collect();
        if ends.len() > 5000 {
            return vec![];
        }
        let mut out = vec![];
        // drafting slips first: an end that stops just short of another point
        // (under 2.5 cm) is joined to it
        const SLIP: f64 = 0.025;
        let pts: Vec<(Id, DVec3)> = nb.keys().map(|v| (*v, m.p(*v))).collect();
        let mut fixed = std::collections::HashSet::new();
        for (e, p, _) in &ends {
            crate::deadline::poll();
            let near = pts.iter().filter(|(v, q)| v != e && !nb[e].contains(v) && q.distance(*p) < SLIP).min_by(|a, b| a.1.distance(*p).total_cmp(&b.1.distance(*p)));
            if let Some((v, _)) = near {
                if self.edge(m, *e, *v) {
                    out.push((*e, *v));
                }
                fixed.insert(*e);
                fixed.insert(*v);
            }
        }
        let ends: Vec<(Id, DVec3, DVec3)> = ends.into_iter().filter(|(e, ..)| !fixed.contains(e)).collect();
        let mut pairs = vec![];
        for (i, (a, pa, da)) in ends.iter().enumerate() {
            crate::deadline::poll();
            for (b, pb, db) in &ends[i + 1..] {
                let gap = *pb - *pa;
                let d = gap.length();
                // parallel lines ending the same way, the gap straight across them
                if d < 0.01 || d > MAX || da.dot(*db) < 0.98 || (gap / d).dot(*da).abs() > 0.2 {
                    continue;
                }
                pairs.push((d, *a, *b));
            }
        }
        pairs.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut used = std::collections::HashSet::new();
        for (_, a, b) in pairs {
            if used.contains(&a) || used.contains(&b) {
                continue;
            }
            used.insert(a);
            used.insert(b);
            if self.edge(m, a, b) {
                out.push((a, b));
            }
        }
        out
    }

    /// Split flat edges where they cross or where one ends on another (CAD
    /// walls meet in T-junctions without sharing a point), so the faces they
    /// enclose can be found. `es` are one level's edges; returns the new set.
    fn node(&mut self, m: &mut Model, es: &[(Id, Id)]) -> Vec<(Id, Id)> {
        use glam::DVec2;
        const TOL: f64 = 1e-4; // 0.1 mm: ends this close to a line are on it
        let n = es.len();
        if n < 2 || n > 200_000 {
            return es.to_vec();
        }
        let seg: Vec<(DVec2, DVec2)> = es.iter().map(|(a, b)| (m.p(*a).truncate(), m.p(*b).truncate())).collect();
        let z = m.p(es[0].0).z;
        let lo = seg.iter().fold(DVec2::splat(f64::MAX), |l, (a, b)| l.min(*a).min(*b));
        let hi = seg.iter().fold(DVec2::splat(f64::MIN), |h, (a, b)| h.max(*a).max(*b));
        // cells about as big as a typical segment is long, on each axis (long thin drawings, such as a
        // long zigzag, would otherwise put every segment in a whole column of cells)
        let (mut sx, mut sy) = (0.0, 0.0);
        for (a, b) in &seg {
            crate::deadline::poll();
            sx += (a.x - b.x).abs();
            sy += (a.y - b.y).abs();
        }
        let span = (hi - lo).max(DVec2::splat(1e-9));
        let mut g2 = DVec2::new((span.x / (sx / n as f64).max(span.x / 512.0)).ceil().clamp(1.0, 512.0), (span.y / (sy / n as f64).max(span.y / 512.0)).ceil().clamp(1.0, 512.0));
        let budget = (4 * n).max(16) as f64;
        if g2.x * g2.y > budget {
            g2 *= (budget / (g2.x * g2.y)).sqrt();
            g2 = g2.floor().max(DVec2::ONE);
        }
        let (gx, gy) = (g2.x as usize, g2.y as usize);
        let cell = (span / g2).max(DVec2::splat(1e-9));
        let at = |p: DVec2| -> (usize, usize) {
            let c = ((p - lo) / cell).floor();
            ((c.x.max(0.0) as usize).min(gx - 1), (c.y.max(0.0) as usize).min(gy - 1))
        };
        let mut grid: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (i, (a, b)) in seg.iter().enumerate() {
            crate::deadline::poll();
            let (c0, c1) = (at(a.min(*b) - TOL), at(a.max(*b) + TOL));
            // a long diagonal would fill a big block of cells; that's still bounded by g²
            if tick((c1.0 - c0.0 + 1) * (c1.1 - c0.1 + 1)) {
                return es.to_vec();
            }
            for x in c0.0..=c1.0 {
                for y in c0.1..=c1.1 {
                    grid.entry((x, y)).or_default().push(i);
                }
            }
        }
        // split points per segment, as parameters along it
        let mut cuts: Vec<Vec<f64>> = vec![vec![]; n];
        let mut ncuts = 0usize;
        let bbox: Vec<(DVec2, DVec2)> = seg.iter().map(|(a, b)| (a.min(*b) - DVec2::splat(TOL), a.max(*b) + DVec2::splat(TOL))).collect();
        for (&cellkey, list) in grid.iter() {
            crate::deadline::poll();
            if tick(list.len()) {
                // out of time: leave the lines as they were (the build is being abandoned)
                return es.to_vec();
            }
            for (k, &i) in list.iter().enumerate() {
                if tick(list.len() - k) {
                    return es.to_vec();
                }
                for &j in &list[k + 1..] {
                    // boxes apart: they can't meet; and a pair is looked at once, in the
                    // cell holding the corner of the boxes' overlap
                    let (bi, bj) = (&bbox[i], &bbox[j]);
                    if bi.1.x < bj.0.x || bj.1.x < bi.0.x || bi.1.y < bj.0.y || bj.1.y < bi.0.y || at(bi.0.max(bj.0)) != cellkey {
                        continue;
                    }
                    let ((p, p2), (q, q2)) = (seg[i], seg[j]);
                    let (r, sv) = (p2 - p, q2 - q);
                    let (lr, ls) = (r.length(), sv.length());
                    if lr < 1e-12 || ls < 1e-12 {
                        continue;
                    }
                    let den = r.perp_dot(sv);
                    if den.abs() < 1e-12 * lr * ls {
                        // parallel: if on one line, each one's ends inside the other split it
                        if (q - p).perp_dot(r).abs() / lr > TOL {
                            continue;
                        }
                        for (a, len, dir, others, idx) in [(p, lr, r, [q, q2], i), (q, ls, sv, [p, p2], j)] {
                            for o in others {
                                let t = (o - a).dot(dir) / (len * len);
                                if t * len > TOL && (1.0 - t) * len > TOL {
                                    cuts[idx].push(t);
                                }
                            }
                        }
                        continue;
                    }
                    let t = (q - p).perp_dot(sv) / den;
                    let u = (q - p).perp_dot(r) / den;
                    let (et, eu) = (TOL / lr, TOL / ls);
                    if t < -et || t > 1.0 + et || u < -eu || u > 1.0 + eu {
                        continue;
                    }
                    if t > et && t < 1.0 - et {
                        cuts[i].push(t);
                    }
                    if u > eu && u < 1.0 - eu {
                        cuts[j].push(u);
                    }
                    ncuts += 2;
                    if ncuts > MAX_CUTS {
                        stop();
                        return es.to_vec();
                    }
                    if tick(8) {
                        return es.to_vec();
                    }
                }
            }
        }
        let mut out = Vec::with_capacity(n);
        for (i, &(a, b)) in es.iter().enumerate() {
            crate::deadline::poll();
            if cuts[i].is_empty() {
                out.push((a, b));
                continue;
            }
            let c = &mut cuts[i];
            c.sort_by(|x, y| x.total_cmp(y));
            // replace the edge with its pieces
            let key = (a.min(b), a.max(b));
            if let Some(id) = self.ids.remove(&key) {
                m.edges.remove(&id);
            }
            self.edges.remove(&key);
            let (pa, pb) = (m.p(a), m.p(b));
            let mut prev = a;
            for &t in c.iter() {
                let mut q = pa.lerp(pb, t);
                q.z = z;
                let v = self.vertex(m, q);
                if v != prev {
                    self.edge(m, prev, v);
                    out.push((prev, v));
                }
                prev = v;
            }
            if prev != b {
                self.edge(m, prev, b);
                out.push((prev, b));
            }
        }
        // a split may land on an edge that already existed: keep each pair once
        let mut once = std::collections::HashSet::new();
        out.retain(|(a, b)| a != b && once.insert((*a.min(b), *a.max(b))));
        out
    }

    fn path(&mut self, m: &mut Model, p: &[DVec3]) {
        let ids: Vec<Id> = p.iter().map(|q| self.vertex(m, *q)).collect();
        for w in ids.windows(2) {
            if self.edge(m, w[0], w[1]) {
                self.loose.push((w[0], w[1]));
            }
        }
    }

    fn face(&mut self, m: &mut Model, p: &[DVec3]) {
        let mut ids: Vec<Id> = p.iter().map(|q| self.vertex(m, *q)).collect();
        ids.dedup();
        if ids.len() > 1 && ids.first() == ids.last() {
            ids.pop();
        }
        let pts: Vec<DVec3> = ids.iter().map(|v| m.p(*v)).collect();
        let n = crate::geom::newell(&pts);
        let flat = n != DVec3::ZERO && pts.iter().all(|q| (*q - pts[0]).dot(n).abs() < 1e-6);
        for i in 0..ids.len() {
            self.edge(m, ids[i], ids[(i + 1) % ids.len()]);
        }
        if ids.len() >= 3 && flat {
            let id = m.new_id();
            m.faces.insert(id, crate::model::Face { outer: ids, group: Some(self.group), ..Default::default() });
            self.faces += 1;
        }
    }

    /// Faces among the loose edges, one flat level at a time: walk the plan
    /// graph keeping the face on the left; islands become holes.
    fn find_faces(&mut self, m: &mut Model) -> usize {
        let mut levels: HashMap<i64, Vec<(Id, Id)>> = HashMap::new();
        for &(a, b) in &self.loose {
            let (pa, pb) = (m.p(a), m.p(b));
            if (pa.z - pb.z).abs() < 1e-6 {
                levels.entry((pa.z / 1e-5).round() as i64).or_default().push((a, b));
            }
        }
        let mut made = 0;
        for (_, es) in levels {
            if late() {
                break;
            }
            let mut es = self.node(m, &es);
            if late() {
                break;
            }
            if self.walls {
                let j = self.jambs(m, &es);
                es.extend(j);
            }
            made += faces_in_plan(m, &es, self.group);
        }
        made
    }
}

fn faces_in_plan(m: &mut Model, es: &[(Id, Id)], group: Id) -> usize {
    // neighbours, without dangling ends (they can't bound a face)
    let mut nb: HashMap<Id, Vec<Id>> = HashMap::new();
    for &(a, b) in es {
        nb.entry(a).or_default().push(b);
        nb.entry(b).or_default().push(a);
    }
    // peel the dangling ends with a work list (rescanning every vertex per round made a long open chain quadratic)
    let mut work: Vec<Id> = nb.iter().filter(|(_, v)| v.len() < 2).map(|(k, _)| *k).collect();
    while let Some(v) = work.pop() {
        crate::deadline::poll();
        if let Some(ns) = nb.remove(&v) {
            for n in ns {
                if let Some(l) = nb.get_mut(&n) {
                    l.retain(|x| *x != v);
                    if l.len() < 2 {
                        work.push(n);
                    }
                }
            }
        }
    }
    if nb.is_empty() {
        return 0;
    }
    let xy = |v: Id| m.p(v).truncate();
    // neighbours in counter-clockwise order
    for (v, ns) in nb.iter_mut() {
        let c = xy(*v);
        ns.sort_by(|a, b| {
            let (da, db) = (xy(*a) - c, xy(*b) - c);
            da.y.atan2(da.x).partial_cmp(&db.y.atan2(db.x)).unwrap()
        });
    }
    let mut used: std::collections::HashSet<(Id, Id)> = Default::default();
    let mut pos: Vec<(Vec<Id>, f64)> = vec![];
    let mut neg: Vec<Vec<Id>> = vec![];
    let starts: Vec<(Id, Id)> = nb.iter().flat_map(|(v, ns)| ns.iter().map(move |n| (*v, *n))).collect();
    for (a0, b0) in starts {
        crate::deadline::poll();
        if used.contains(&(a0, b0)) {
            continue;
        }
        if late() {
            return 0;
        }
        let mut cyc = vec![a0];
        let (mut u, mut v) = (a0, b0);
        let mut ok = true;
        loop {
            used.insert((u, v));
            if v == a0 {
                break;
            }
            cyc.push(v);
            if cyc.len() > 100_000 || tick(1) {
                ok = false;
                break;
            }
            // the next edge clockwise from the way back: the face stays on the left
            let ns = &nb[&v];
            let i = ns.iter().position(|x| *x == u).unwrap();
            let w = ns[(i + ns.len() - 1) % ns.len()];
            u = v;
            v = w;
        }
        if !ok || cyc.len() < 3 {
            continue;
        }
        let pts: Vec<glam::DVec2> = cyc.iter().map(|v| xy(*v)).collect();
        let area = (0..pts.len()).map(|i| pts[i].perp_dot(pts[(i + 1) % pts.len()])).sum::<f64>() / 2.0;
        if area > 1e-12 {
            pos.push((cyc, area));
        } else if area < -1e-12 {
            neg.push(cyc);
        }
    }
    // each island's outline (a clockwise cycle) is a hole in the smallest face around it
    let mut holes: HashMap<usize, Vec<Vec<Id>>> = HashMap::new();
    // each face's outline and bounding box once, so most candidates are ruled out by the box
    let polys: Vec<(Vec<glam::DVec2>, glam::DVec2, glam::DVec2)> = pos
        .iter()
        .map(|(c, _)| {
            let pts: Vec<glam::DVec2> = c.iter().map(|v| xy(*v)).collect();
            let lo = pts.iter().fold(glam::DVec2::splat(f64::MAX), |a, p| a.min(*p));
            let hi = pts.iter().fold(glam::DVec2::splat(f64::MIN), |a, p| a.max(*p));
            (pts, lo, hi)
        })
        .collect();
    // a grid over the faces' boxes, so an island looks only at faces near it (not at all of them)
    let (glo, ghi) = polys.iter().fold((glam::DVec2::splat(f64::MAX), glam::DVec2::splat(f64::MIN)), |(l, h), (_, lo, hi)| (l.min(*lo), h.max(*hi)));
    let g = ((polys.len() as f64).sqrt().ceil() as usize).clamp(1, 256);
    let cell = ((ghi - glo) / g as f64).max(glam::DVec2::splat(1e-9));
    let cell_of = |p: glam::DVec2| -> (usize, usize) {
        let c = ((p - glo) / cell).floor();
        ((c.x.max(0.0) as usize).min(g - 1), (c.y.max(0.0) as usize).min(g - 1))
    };
    let mut grid: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    if !neg.is_empty() {
        for (i, (_, lo, hi)) in polys.iter().enumerate() {
            crate::deadline::poll();
            let (c0, c1) = (cell_of(*lo), cell_of(*hi));
            if tick((c1.0 - c0.0 + 1) * (c1.1 - c0.1 + 1)) {
                return 0;
            }
            for x in c0.0..=c1.0 {
                for y in c0.1..=c1.1 {
                    grid.entry((x, y)).or_default().push(i);
                }
            }
        }
    }
    for h in neg {
        let p = xy(h[0]);
        // a point just inside the island's outline isn't needed: any outline point is
        // outside every face of its own island, so only faces around it contain it
        let cands = grid.get(&cell_of(p)).map(Vec::as_slice).unwrap_or(&[]);
        if tick(cands.len() + 1) {
            return 0;
        }
        let around = cands
            .iter()
            .filter(|&&i| {
                let (pts, lo, hi) = &polys[i];
                p.cmpge(*lo).all() && p.cmple(*hi).all() && !pos[i].0.contains(&h[0]) && crate::geom::inside(p, pts)
            })
            .min_by(|&&a, &&b| pos[a].1.partial_cmp(&pos[b].1).unwrap());
        if let Some(&i) = around {
            holes.entry(i).or_default().push(h);
        }
    }
    let n = pos.len();
    if m.faces.len() + n > MAX_FACES {
        stop();
        return 0;
    }
    for (i, (outer, _)) in pos.into_iter().enumerate() {
        crate::deadline::poll();
        let id = m.new_id();
        m.faces.insert(id, crate::model::Face { outer, holes: holes.remove(&i).unwrap_or_default(), group: Some(group), ..Default::default() });
    }
    n
}

/// What `raise_walls` did.
pub struct Raised {
    pub walls: usize,
    /// window openings left in them
    pub windows: usize,
    /// the layers (groups) it looked in
    pub layers: Vec<String>,
}

/// A straight prism over `loops` (outline counter-clockwise from above, holes
/// clockwise) from `lo` to `hi`. `floor`: an existing face at `lo` to turn
/// face-down as its bottom (else a new bottom is made).
#[allow(clippy::too_many_arguments)]
fn prism(m: &mut Model, have: &mut std::collections::HashSet<(Id, Id)>, loops: &[Vec<Id>], group: Option<Id>, lo: f64, hi: f64, floor: Option<Id>, material: Option<String>) {
    let at = |m: &mut Model, v: Id, z: f64, map: &mut HashMap<Id, Id>| -> Id {
        if let Some(x) = map.get(&v) {
            return *x;
        }
        let mut p = m.p(v);
        p.z = z;
        let id = m.new_id();
        m.vertices.insert(id, crate::model::Vertex { p, group });
        map.insert(v, id);
        id
    };
    let (mut bot, mut top) = (HashMap::new(), HashMap::new());
    let mut edge = |m: &mut Model, a: Id, b: Id| {
        if have.insert((a.min(b), a.max(b))) {
            let id = m.new_id();
            m.edges.insert(id, crate::model::Edge { a, b, group, ..Default::default() });
        }
    };
    let bl: Vec<Vec<Id>> = loops
        .iter()
        .map(|l| l.iter().map(|v| if floor.is_some() { *v } else { at(m, *v, lo, &mut bot) }).collect())
        .collect();
    let tl: Vec<Vec<Id>> = loops.iter().map(|l| l.iter().map(|v| at(m, *v, hi, &mut top)).collect()).collect();
    for (b, t) in bl.iter().zip(&tl) {
        for i in 0..b.len() {
            let j = (i + 1) % b.len();
            edge(m, b[i], b[j]);
            edge(m, b[i], t[i]);
            edge(m, t[i], t[j]);
            let side = m.new_id();
            m.faces.insert(side, crate::model::Face { outer: vec![b[i], b[j], t[j], t[i]], group, material: material.clone(), ..Default::default() });
        }
    }
    let cap = m.new_id();
    m.faces.insert(cap, crate::model::Face { outer: tl[0].clone(), holes: tl[1..].to_vec(), group, material: material.clone(), ..Default::default() });
    // the bottom faces down
    let down = |l: &Vec<Id>| l.iter().rev().copied().collect::<Vec<Id>>();
    let bottom = crate::model::Face { outer: down(&bl[0]), holes: bl[1..].iter().map(down).collect(), group, material, ..Default::default() };
    match floor {
        Some(id) => {
            m.faces.insert(id, bottom);
        }
        None => {
            let id = m.new_id();
            m.faces.insert(id, bottom);
        }
    }
}

/// Wall layers by their usual names (AIA A-WALL, Spanish MURO, French MUR,
/// German WAND, Norwegian VEGG, Italian PARETE...).
fn wallish(name: &str) -> bool {
    let n = name.to_lowercase();
    ["wall", "muro", "mur", "wand", "vegg", "pared", "parete", "tabique"].iter().any(|w| n.contains(w))
}

/// Walls from a plan: the flat, thin faces of a drawing (bands between the two
/// lines of a wall, `max_thickness` across at most) pulled up `height`. Looks
/// in the group's wall layers when it has any, else in the whole group. Windows
/// found on the plan get a wall below the `sill` and above the `head`, open between.
pub fn raise_walls_with(m: &mut Model, group: Id, height: f64, max_thickness: f64, sill: f64, head: f64) -> Result<Raised> {
    if !m.groups.contains_key(&group) {
        anyhow::bail!("no group {group}");
    }
    if !(height > 0.0 && height < 1000.0) || !(max_thickness > 0.0) {
        anyhow::bail!("height must be above 0 (and the wall thickness too)");
    }
    // the group and everything inside it
    let all: Vec<Id> = m.subtree(group).into_iter().collect();
    let named: Vec<Id> = all.iter().copied().filter(|g| wallish(&m.groups[g].name) || m.groups[g].tag.as_deref().is_some_and(wallish)).collect();
    let look: Vec<Id> = if named.is_empty() { all } else { named };
    let mut picked = vec![];
    let look_set: std::collections::HashSet<Id> = look.iter().copied().collect();
    for (id, f) in &m.faces {
        crate::deadline::poll();
        if !f.group.is_some_and(|g| look_set.contains(&g)) || f.hidden {
            continue;
        }
        let n = m.normal(*id);
        if n.z.abs() < 1.0 - 1e-6 {
            continue;
        }
        // a band's thickness: twice its area over its perimeter
        let ring = |l: &[Id]| -> (f64, f64) {
            let p: Vec<DVec3> = l.iter().map(|v| m.p(*v)).collect();
            let a = p.iter().zip(p.iter().cycle().skip(1)).map(|(a, b)| a.truncate().perp_dot(b.truncate())).sum::<f64>().abs() / 2.0;
            let per = p.iter().zip(p.iter().cycle().skip(1)).map(|(a, b)| a.distance(*b)).sum::<f64>();
            (a, per)
        };
        let (mut area, mut per) = ring(&f.outer);
        for h in &f.holes {
            let (a, p) = ring(h);
            area -= a;
            per += p;
        }
        if per <= 0.0 || area < 1e-4 {
            continue;
        }
        let thick = 2.0 * area / per;
        let window = f.material.as_deref() == Some(WINDOW);
        if window || (thick <= max_thickness && thick > 0.01) {
            picked.push((*id, n.z.signum(), window));
        }
    }
    // extrude each band straight up (a wall is a prism: no need for push/pull's
    // checks, which search the whole model for every edge)
    let mut have: std::collections::HashSet<(Id, Id)> = m.edges.values().map(|e| (e.a.min(e.b), e.a.max(e.b))).collect();
    let mut walls = 0;
    let mut windows = 0;
    for (id, up, window) in picked {
        crate::deadline::poll();
        let Some(f) = m.faces.get(&id).cloned() else { continue };
        // loops counter-clockwise about +Z for the outline, clockwise for holes
        let mut loops: Vec<Vec<Id>> = f.loops().cloned().collect();
        if up < 0.0 {
            for l in &mut loops {
                l.reverse();
            }
        }
        if window && head < height && sill < head {
            // below the sill, and above the head
            let base = m.p(loops[0][0]).z;
            if sill > 0.0 {
                prism(m, &mut have, &loops, f.group, base, base + sill, Some(id), None);
            } else {
                m.faces.remove(&id);
            }
            prism(m, &mut have, &loops, f.group, base + head, base + height, None, None);
            windows += 1;
            continue;
        }
        let base = m.p(loops[0][0]).z;
        prism(m, &mut have, &loops, f.group, base, base + height, Some(id), f.material.clone().filter(|x| x != WINDOW));
        walls += 1;
    }
    let layers = look.iter().filter(|g| **g != group).map(|g| m.groups[g].name.clone()).collect();
    Ok(Raised { walls, windows, layers })
}
