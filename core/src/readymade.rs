//! Ready-made shapes (#1020): box, cylinder, sphere, cone, pyramid, wedge, half sphere and tube, each a closed solid in
//! a group of its own, standing on a point. The group remembers its sizes (a `recipe::Part::Shape`), so they can be
//! typed again later.

use crate::model::{Face, Id, Lookup, Model, MIN_SIZE};
use anyhow::{bail, Result};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

/// What the shapes are called in a command, in the order the app shows them.
pub const SHAPES: [&str; 8] = ["box", "cylinder", "sphere", "cone", "pyramid", "wedge", "half_sphere", "tube"];
pub const MIN_SIDES: u32 = 3;
pub const MAX_SIDES: u32 = 128;
const ROUND_SIDES: u32 = 48;
const BALL_SIDES: u32 = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeSpec {
    /// one of `SHAPES`
    pub shape: String,
    /// the middle of the underside
    pub at: [f64; 3],
    /// which way it stands: up, or away from the face it was placed on
    pub normal: [f64; 3],
    /// degrees about `normal`
    pub turn: f64,
    /// the diameter of a round one
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    /// how thick a tube's wall is
    pub wall: f64,
    /// how many sides a round one has
    pub sides: u32,
}

/// The shape's points, and its faces as rings of them (each with a hole or none), anticlockwise from outside.
type Mesh = (Vec<DVec3>, Vec<(Vec<usize>, Option<Vec<usize>>)>);

impl ShapeSpec {
    /// Sizes left out: as deep and as tall as it is wide, a wall a fifth of the width.
    #[allow(clippy::too_many_arguments)]
    pub fn new(shape: &str, at: [f64; 3], normal: [f64; 3], turn: f64, width: f64, depth: Option<f64>, height: Option<f64>, wall: Option<f64>, sides: Option<u32>) -> Self {
        let ball = matches!(shape, "sphere" | "half_sphere");
        Self {
            shape: shape.into(),
            at,
            normal,
            turn,
            width,
            depth: depth.unwrap_or(width),
            height: height.unwrap_or(width),
            wall: wall.unwrap_or(width / 5.0),
            sides: sides.unwrap_or(if ball { BALL_SIDES } else { ROUND_SIDES }),
        }
    }

    /// The sizes this shape has.
    pub(crate) fn editable(&self) -> &'static [&'static str] {
        match self.shape.as_str() {
            "box" | "pyramid" | "wedge" => &["width", "depth", "height"],
            "cylinder" | "cone" => &["width", "height", "sides"],
            "sphere" | "half_sphere" => &["width", "sides"],
            "tube" => &["width", "height", "wall", "sides"],
            _ => &[],
        }
    }

    pub(crate) fn title(&self) -> &'static str {
        match self.shape.as_str() {
            "box" => "Box",
            "cylinder" => "Cylinder",
            "sphere" => "Sphere",
            "cone" => "Cone",
            "pyramid" => "Pyramid",
            "wedge" => "Wedge",
            "half_sphere" => "Half sphere",
            _ => "Tube",
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        if !SHAPES.contains(&self.shape.as_str()) {
            bail!("no shape called {:?} (there is {})", self.shape, SHAPES.join(", "));
        }
        let has = |k: &str| self.editable().contains(&k);
        let sizes = [("width", self.width), ("depth", self.depth), ("height", self.height), ("wall", self.wall)];
        for (name, v) in sizes {
            if !crate::model::sane(v) {
                bail!("the {name} is out of range");
            }
            if has(name) && v < MIN_SIZE {
                bail!("the {name} must be at least 0.01 mm");
            }
        }
        if has("sides") && !(MIN_SIDES..=MAX_SIDES).contains(&self.sides) {
            bail!("sides are {MIN_SIDES} to {MAX_SIDES}");
        }
        if has("wall") && self.wall > self.width / 2.0 - MIN_SIZE {
            bail!("the wall must be thinner than half the tube's diameter");
        }
        if !crate::model::sane(self.turn) || !self.at.iter().chain(&self.normal).all(|&x| crate::model::sane(x)) || DVec3::from(self.normal).normalize_or_zero() == DVec3::ZERO {
            bail!("the shape's place is out of range");
        }
        // points closer than the model's own tolerance would run together and leave the solid open
        let (pts, faces) = self.mesh();
        let tight = faces.iter().any(|(l, h)| [Some(l), h.as_ref()].into_iter().flatten().any(|l| (0..l.len()).any(|i| pts[l[i]].distance(pts[l[(i + 1) % l.len()]]) < 4.0 * crate::model::WELD)));
        if tight {
            bail!("too small for {} sides", self.sides);
        }
        Ok(())
    }

    /// Points and faces, standing on the origin with Z up.
    fn mesh(&self) -> Mesh {
        let (x, y, h, r) = (self.width / 2.0, self.depth / 2.0, self.height, self.width / 2.0);
        let n = self.sides.clamp(MIN_SIDES, MAX_SIDES) as usize;
        let ring = |r: f64, z: f64| (0..n).map(move |i| TAU * i as f64 / n as f64).map(move |a| DVec3::new(r * a.cos(), r * a.sin(), z));
        let floor = |z: f64| [DVec3::new(-x, -y, z), DVec3::new(x, -y, z), DVec3::new(x, y, z), DVec3::new(-x, y, z)];
        // the band of faces between a ring starting at `a` and the ring above it starting at `b`
        let band = |a: usize, b: usize| (0..n).map(move |i| (vec![a + i, a + (i + 1) % n, b + (i + 1) % n, b + i], None));
        let up = |a: usize| (a..a + n).collect::<Vec<_>>();
        let down = |a: usize| (a..a + n).rev().collect::<Vec<_>>();
        let mut pts: Vec<DVec3> = vec![];
        let mut faces = vec![];
        match self.shape.as_str() {
            "box" => {
                pts.extend(floor(0.0));
                pts.extend(floor(h));
                faces.extend([vec![3, 2, 1, 0], vec![4, 5, 6, 7], vec![0, 1, 5, 4], vec![1, 2, 6, 5], vec![2, 3, 7, 6], vec![3, 0, 4, 7]].map(|l| (l, None)));
            }
            "pyramid" => {
                pts.extend(floor(0.0));
                pts.push(DVec3::Z * h);
                faces.extend([vec![3, 2, 1, 0], vec![0, 1, 4], vec![1, 2, 4], vec![2, 3, 4], vec![3, 0, 4]].map(|l| (l, None)));
            }
            "wedge" => {
                // upright at the left, sloping down to the right
                pts.extend(floor(0.0));
                pts.extend([DVec3::new(-x, -y, h), DVec3::new(-x, y, h)]);
                faces.extend([vec![3, 2, 1, 0], vec![0, 1, 4], vec![1, 2, 5, 4], vec![2, 3, 5], vec![3, 0, 4, 5]].map(|l| (l, None)));
            }
            "cylinder" => {
                pts.extend(ring(r, 0.0).chain(ring(r, h)));
                faces.extend([(down(0), None), (up(n), None)]);
                faces.extend(band(0, n));
            }
            "cone" => {
                pts.extend(ring(r, 0.0));
                pts.push(DVec3::Z * h);
                faces.push((down(0), None));
                faces.extend((0..n).map(|i| (vec![i, (i + 1) % n, n], None)));
            }
            "tube" => {
                let inner = r - self.wall;
                pts.extend(ring(r, 0.0).chain(ring(r, h)).chain(ring(inner, 0.0)).chain(ring(inner, h)));
                faces.extend([(down(0), Some(up(2 * n))), (up(n), Some(down(3 * n)))]);
                faces.extend(band(0, n));
                faces.extend(band(2 * n, 3 * n).map(|(l, _)| (l.into_iter().rev().collect(), None)));
            }
            _ => {
                let half = self.shape == "half_sphere";
                // an even number of rows, so a ring runs round the widest part
                let quarter = (n / 4).max(2);
                let rows = if half { quarter } else { 2 * quarter };
                let at = |k: usize| (PI / 2.0) * (k as f64 / quarter as f64) - if half { 0.0 } else { PI / 2.0 };
                let lift = if half { 0.0 } else { r };
                let from = if half { 0 } else { 1 };
                for k in from..rows {
                    pts.extend(ring(r * at(k).cos(), lift + r * at(k).sin()));
                }
                let rings = rows - from;
                let top = pts.len();
                pts.push(DVec3::Z * (lift + r));
                for k in 1..rings {
                    faces.extend(band((k - 1) * n, k * n));
                }
                faces.extend((0..n).map(|i| (vec![(rings - 1) * n + i, (rings - 1) * n + (i + 1) % n, top], None)));
                if half {
                    faces.push((down(0), None));
                } else {
                    pts.push(DVec3::ZERO);
                    faces.extend((0..n).map(|i| (vec![(i + 1) % n, i, top + 1], None)));
                }
            }
        }
        (pts, faces)
    }
}

impl Model {
    /// A ready-made shape in a group of its own.
    pub(crate) fn ready_made(&mut self, s: &ShapeSpec) -> Result<Id> {
        s.check()?;
        let n = DVec3::from(s.normal).normalize();
        let level = if n.z.abs() > 0.999_999 { DVec3::X } else { DVec3::Z.cross(n).normalize() };
        let side = n.cross(level);
        let (sin, cos) = s.turn.to_radians().sin_cos();
        let (u, v) = (level * cos + side * sin, side * cos - level * sin);
        let at = DVec3::from(s.at);
        let (pts, faces) = s.mesh();
        let pts: Vec<DVec3> = pts.into_iter().map(|p| at + u * p.x + v * p.y + n * p.z).collect();
        if pts.iter().any(|p| !crate::model::sane3(*p)) {
            bail!("the shape would be outside the model's range");
        }
        self.check_room(pts.len() * 2 + faces.len() * 2)?;
        let (g, _) = self.in_new_group(s.title(), |m| {
            let group = m.active_group;
            let mut look = Lookup::default();
            let ids = pts.iter().map(|&p| m.vertex_with(p, group, &mut look)).collect::<Result<Vec<Id>>>()?;
            let on = |l: Vec<usize>| l.into_iter().map(|i| ids[i]).collect::<Vec<Id>>();
            let mut made = Vec::with_capacity(faces.len());
            let mut rims = vec![];
            for (outer, hole) in faces {
                let face = Face { outer: on(outer), holes: hole.map(on).into_iter().collect(), group, ..Default::default() };
                rims.extend(face.loops().filter(|l| s.editable().contains(&"sides") && l.len() > 4).cloned());
                made.push(m.insert_face_with(face, &mut look));
            }
            m.soften_smooth(&made);
            // each round rim is one curve, picked and measured as a circle
            for l in rims {
                let curve = m.new_id();
                for i in 0..l.len() {
                    if let Some(e) = m.find_edge_with(l[i], l[(i + 1) % l.len()], &mut look).and_then(|e| m.edges.get_mut(&e)) {
                        e.curve = Some(curve);
                    }
                }
            }
            Ok(())
        })?;
        Ok(g)
    }
}
