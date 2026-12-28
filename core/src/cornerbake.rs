//! A picture on a mesh, turned into colours at its corners (`Face::vcol`), for where the picture itself can't go along
//! (a shared model, see `community`). A finely divided mesh, such as a scan or an imported chair, keeps its look; a big
//! plain face gets about the picture's average.

use crate::geom;
use crate::model::{Face, FaceColors, Id, Model, Texture, Vertex};
use crate::pt::srgb_to_linear;
use crate::texmap::{sample, Images, Mapping};
use glam::DVec3;
use image::RgbImage;
use std::collections::{BTreeSet, HashMap};

/// A triangle is looked at in at most this many places, squared: a wall of bricks is averaged, not read brick by brick.
const MAX_STEPS: f64 = 16.0;

type Key = [u64; 3];
fn key(p: DVec3) -> Key {
    p.to_array().map(f64::to_bits)
}

/// Give every face of `to` that wears a picture in `from` (the same faces, by id) the picture's colours at its corners, over
/// a white material. A picture that can't be read is passed over: its faces keep the material's own colour.
pub fn bake(from: &Model, to: &mut Model, images: &Images) {
    let mut white = BTreeSet::new();
    let Model { faces, vertices, materials, .. } = to;
    for (id, face) in faces.iter_mut() {
        crate::deadline::poll();
        let Some(worn) = from.faces.get(id) else { continue };
        let Some(name) = worn.material.as_deref() else { continue };
        let Some(t) = from.materials.get(name).and_then(|m| m.texture.as_ref()) else { continue };
        let Some(img) = images.get(name) else { continue };
        let at = |v: &Id| vertices.get(v).map(|x: &Vertex| x.p);
        let Some(loops) = worn.loops().map(|l| l.iter().map(at).collect::<Option<Vec<DVec3>>>()).collect::<Option<Vec<_>>>() else { continue };
        face.vcol = Some(corners(worn, &loops, t, img));
        white.extend(face.material.clone());
    }
    for name in white {
        if let Some(m) = materials.get_mut(&name) {
            m.color = [1.0; 3];
        }
    }
}

/// The picture's colours around each corner of `f` (linear light, as corner colours are), times what was painted there.
fn corners(f: &Face, loops: &[Vec<DVec3>], t: &Texture, img: &RgbImage) -> FaceColors {
    let n = geom::newell(&loops[0]);
    let own: HashMap<Key, [f64; 2]> = match f.uv.as_ref().filter(|u| u.fits(f)) {
        Some(u) => loops.iter().zip(std::iter::once(&u.outer).chain(&u.holes)).flat_map(|(ps, us)| ps.iter().zip(us)).map(|(p, u)| (key(*p), u.map(f64::from))).collect(),
        None => HashMap::new(),
    };
    let plane = Mapping::of_place(t, f.tex.as_ref().filter(|p| f.material.as_deref() == Some(p.material.as_str())), n);
    let uv = |p: DVec3| own.get(&key(p)).copied().unwrap_or_else(|| plane.uv(p));
    let mut sums: HashMap<Key, ([f64; 3], f64)> = HashMap::new();
    let mut all = ([0.0; 3], 0.0);
    for tri in geom::triangulate(&loops[0], &loops[1..], n) {
        let c = tri.map(uv);
        let texels = ((c[1][0] - c[0][0]) * (c[2][1] - c[0][1]) - (c[2][0] - c[0][0]) * (c[1][1] - c[0][1])).abs() * img.width() as f64 * img.height() as f64;
        let steps = texels.sqrt().ceil().clamp(4.0, MAX_STEPS) as usize;
        let area = (tri[1] - tri[0]).cross(tri[2] - tri[0]).length().max(1e-12);
        let mut near = [([0.0; 3], 0.0); 3];
        for i in 0..steps * steps {
            // spread evenly but in no rows (the R2 sequence), always the same: rows would keep step with a repeating
            // picture and see only its white squares
            let (a, b) = ((0.5 + i as f64 * 0.754_877_666_246_692_7).fract(), (0.5 + i as f64 * 0.569_840_290_998_053_2).fract());
            let (a, b) = if a + b > 1.0 { (1.0 - a, 1.0 - b) } else { (a, b) };
            let w = [1.0 - a - b, a, b];
            let rgb = sample(img, [0, 1].map(|k| w[0] * c[0][k] + w[1] * c[1][k] + w[2] * c[2][k])).map(|x| srgb_to_linear(x) as f64);
            for (k, sum) in near.iter_mut().enumerate() {
                // mostly what is nearest to the corner
                add(sum, rgb, w[k].powi(3) * area);
            }
        }
        for (p, (rgb, w)) in tri.into_iter().zip(near) {
            let mean = rgb.map(|x| x / w);
            add(sums.entry(key(p)).or_default(), mean, w);
            add(&mut all, mean, w);
        }
    }
    let painted = f.vcol.as_ref().filter(|v| v.fits(f));
    let ring = |ps: &[DVec3], tint: Option<&Vec<[f32; 4]>>| {
        let of = |(i, p): (usize, &DVec3)| {
            // a corner no triangle has takes the face's average (white when there is no triangle at all)
            let (rgb, w) = sums.get(&key(*p)).copied().unwrap_or(all);
            let [r, g, b, a] = tint.map_or([1.0; 4], |t| t[i]);
            let mut out = [1.0; 4];
            for (k, painted) in [r, g, b].into_iter().enumerate() {
                let c = if w > 0.0 { rgb[k] / w } else { 1.0 } * (1.0 + (painted as f64 - 1.0) * a as f64);
                // a thousandth is finer than the eye, and keeps the file small
                out[k] = ((c * 1000.0).round() / 1000.0) as f32;
            }
            out
        };
        ps.iter().enumerate().map(of).collect::<Vec<_>>()
    };
    FaceColors { outer: ring(&loops[0], painted.map(|v| &v.outer)), holes: loops[1..].iter().enumerate().map(|(i, h)| ring(h, painted.map(|v| &v.holes[i]))).collect() }
}

fn add(sum: &mut ([f64; 3], f64), rgb: [f64; 3], w: f64) {
    for k in 0..3 {
        sum.0[k] += rgb[k] * w;
    }
    sum.1 += w;
}
