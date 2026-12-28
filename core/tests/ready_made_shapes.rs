//! Ready-made shapes (#1020): closed solids of exact sizes that remember them.

use serde_json::{json, Value};
use sketchcraft::Engine;

const SHAPES: [&str; 8] = ["box", "cylinder", "sphere", "cone", "pyramid", "wedge", "half_sphere", "tube"];

fn ok(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{v} -> {r}");
    r
}

fn fails(e: &mut Engine, v: Value) -> String {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], false, "{v} should fail -> {r}");
    r["error"].as_str().unwrap_or_default().to_string()
}

fn make(e: &mut Engine, v: Value) -> u64 {
    ok(e, v)["group"].as_u64().unwrap()
}

/// How far the group reaches along each axis: (least, most).
fn reach(e: &Engine, g: u64) -> [(f64, f64); 3] {
    [0, 1, 2].map(|k| e.model.vertices.values().filter(|v| v.group == Some(g as u32)).map(|v| v.p[k]).fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x))))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn volume(e: &mut Engine, g: u64) -> f64 {
    ok(e, json!({"cmd": "volume", "id": g}))["volume"].as_f64().unwrap()
}

#[test]
fn every_shape_is_a_closed_solid_of_the_size_asked_for() {
    use std::f64::consts::PI;
    for shape in SHAPES {
        let mut e = Engine::new();
        let g = make(&mut e, json!({"cmd": "shape", "shape": shape, "at": [1, 2, 0.5], "width": 0.04, "depth": 0.03, "height": 0.05, "wall": 0.005}));
        let solid = ok(&mut e, json!({"cmd": "check_solid", "ids": [g]}));
        assert!(!solid.to_string().contains("\"solid\":false"), "{shape}: {solid}");
        let [x, y, z] = reach(&e, g);
        let flat_sided = ["box", "pyramid", "wedge"].contains(&shape);
        let depth = if flat_sided { 0.03 } else { 0.04 };
        let height = match shape {
            "sphere" => 0.04,
            "half_sphere" => 0.02,
            _ => 0.05,
        };
        assert!(near(x.0, 0.98) && near(x.1, 1.02), "{shape} x {x:?}");
        assert!(near(y.0, 2.0 - depth / 2.0) && near(y.1, 2.0 + depth / 2.0), "{shape} y {y:?}");
        assert!(near(z.0, 0.5) && near(z.1, 0.5 + height), "{shape} z {z:?}");
        let r: f64 = 0.02;
        let want = match shape {
            "box" => 0.04 * 0.03 * 0.05,
            "pyramid" => 0.04 * 0.03 * 0.05 / 3.0,
            "wedge" => 0.04 * 0.03 * 0.05 / 2.0,
            "cylinder" => PI * r * r * 0.05,
            "cone" => PI * r * r * 0.05 / 3.0,
            "sphere" => 4.0 / 3.0 * PI * r.powi(3),
            "half_sphere" => 2.0 / 3.0 * PI * r.powi(3),
            _ => PI * (r * r - 0.015 * 0.015) * 0.05,
        };
        // a round one is a little under, being made of flats
        let v = volume(&mut e, g);
        // every face looks away from the solid (a tube's inside looks at its middle)
        let middle = glam::DVec3::new(1.0, 2.0, 0.5 + height / 3.0);
        for (&f, face) in &e.model.faces {
            let out = e.model.normal(f).dot(e.model.p(face.outer[0]) - middle);
            let inside = shape == "tube" && face.outer.iter().all(|&v| (e.model.p(v) - middle).truncate().length() < 0.0175);
            assert!(if inside { out < 0.0 } else { out > 0.0 }, "{shape}: a face looks the wrong way");
        }
        assert!(v <= want * 1.000001 && v > want * 0.97, "{shape}: {v} of {want}");
    }
}

#[test]
fn the_sizes_can_be_typed_again_and_stay_exact_after_moving_and_tipping_over() {
    let mut e = Engine::new();
    let g = make(&mut e, json!({"cmd": "shape", "shape": "tube", "at": [0, 0, 0], "width": 0.0245, "height": 0.02, "wall": 0.002}));
    let r = ok(&mut e, json!({"cmd": "part_info", "group": g}));
    assert_eq!((&r["kind"], &r["shape"], &r["edited"]), (&json!("shape"), &json!("tube"), &json!(false)));
    assert_eq!(r["settings"], json!({"width": 0.0245, "height": 0.02, "wall": 0.002, "sides": 48}));
    ok(&mut e, json!({"cmd": "move", "ids": [g], "by": [0.31, 0.17, 0]}));
    for angle in [17.0, 73.0] {
        ok(&mut e, json!({"cmd": "rotate", "ids": [g], "center": [0.1, 0, 0], "axis": [0, 0, 1], "angle": angle}));
    }
    ok(&mut e, json!({"cmd": "rotate", "ids": [g], "center": [0, 0, 0], "axis": [1, 0, 0], "angle": 90}));
    assert_eq!(ok(&mut e, json!({"cmd": "part_info", "group": g}))["edited"], false, "moving and tipping it is not editing it");
    let r = ok(&mut e, json!({"cmd": "rebuild", "group": g, "set": {"height": 0.03}}));
    assert_eq!((&r["settings"]["height"], &r["edited"]), (&json!(0.03), &json!(false)));
    let [_, y, z] = reach(&e, g);
    assert!(near(y.1 - y.0, 0.03), "it lies on its side, so its height runs along y: {y:?}");
    assert!((z.1 - z.0 - 0.0245).abs() < 1e-5, "{z:?}");
    assert_eq!(e.model.groups.len(), 1);
    // scaled out of shape: the sizes no longer describe it
    ok(&mut e, json!({"cmd": "scale", "ids": [g], "center": [0, 0, 0], "factor": [2, 1, 1]}));
    assert!(ok(&mut e, json!({"cmd": "part_info", "group": g}))["kind"].is_null());
}

#[test]
fn a_shape_stands_on_the_face_it_is_placed_on() {
    let mut e = Engine::new();
    for (normal, axis, sign) in [([1, 0, 0], 0, 1.0), ([0, -1, 0], 1, -1.0), ([0, 0, -1], 2, -1.0)] {
        let g = make(&mut e, json!({"cmd": "shape", "shape": "cone", "at": [0, 0, 0], "width": 0.02, "height": 0.05, "normal": normal, "turn": 30}));
        let (lo, hi) = reach(&e, g)[axis];
        assert!(if sign > 0.0 { near(lo, 0.0) && near(hi, 0.05) } else { near(lo, -0.05) && near(hi, 0.0) }, "{normal:?}: {lo}..{hi}");
        assert!(volume(&mut e, g) > 0.0);
    }
}

#[test]
fn paint_stays_when_the_size_changes() {
    let mut e = Engine::new();
    let g = make(&mut e, json!({"cmd": "shape", "shape": "cylinder", "at": [0, 0, 0], "width": 0.02}));
    let faces: Vec<u32> = e.model.faces.keys().copied().collect();
    ok(&mut e, json!({"cmd": "paint", "ids": faces, "color": [1, 0, 0]}));
    ok(&mut e, json!({"cmd": "rebuild", "group": g, "set": {"width": 0.05, "sides": 20}}));
    assert_eq!(e.model.faces.len(), 22);
    assert!(e.model.faces.values().all(|f| f.material.is_some()), "every face keeps the colour");
    // one painted face of a box: only that one
    let mut e = Engine::new();
    let g = make(&mut e, json!({"cmd": "shape", "shape": "box", "at": [0, 0, 0], "width": 0.02}));
    let top = *e.model.faces.keys().find(|&&f| e.model.normal(f).z > 0.9).unwrap();
    ok(&mut e, json!({"cmd": "paint", "ids": [top], "color": [1, 0, 0]}));
    ok(&mut e, json!({"cmd": "rebuild", "group": g, "set": {"height": 0.07}}));
    let red: Vec<f64> = e.model.faces.iter().filter(|(_, f)| f.material.is_some()).map(|(&k, _)| e.model.normal(k).z).collect();
    assert_eq!(red, [1.0]);
}

#[test]
fn few_sides_make_a_crisp_prism_and_round_rims_are_one_curve() {
    let mut e = Engine::new();
    make(&mut e, json!({"cmd": "shape", "shape": "cylinder", "at": [0, 0, 0], "width": 0.02, "sides": 6}));
    assert_eq!(e.model.faces.len(), 8);
    assert!(e.model.edges.values().all(|x| !x.soft), "a six-sided one keeps its corners");
    let mut e = Engine::new();
    make(&mut e, json!({"cmd": "shape", "shape": "cylinder", "at": [0, 0, 0], "width": 0.02}));
    assert_eq!(e.model.edges.values().filter(|x| x.soft).count(), 48, "the sides read as smooth");
    let curves: std::collections::BTreeSet<_> = e.model.edges.values().filter_map(|x| x.curve).collect();
    assert_eq!(curves.len(), 2);
}

#[test]
fn sizes_that_cannot_be_built_are_refused_and_change_nothing() {
    let mut e = Engine::new();
    for (bad, says) in [
        (json!({"shape": "blob", "width": 1}), "no shape called"),
        (json!({"shape": "box", "width": 0}), "width"),
        (json!({"shape": "box", "width": 1, "height": -1}), "height"),
        (json!({"shape": "tube", "width": 0.02, "wall": 0.01}), "thinner"),
        (json!({"shape": "cone", "width": 1, "sides": 2}), "sides"),
        (json!({"shape": "sphere", "width": 1, "sides": 5000}), "sides"),
        (json!({"shape": "sphere", "width": 0.0001, "sides": 128}), "too small"),
        (json!({"shape": "box", "width": 1e300}), "range"),
        (json!({"shape": "box", "width": 1, "normal": [0, 0, 0]}), "place"),
    ] {
        let mut c = bad.clone();
        c["cmd"] = json!("shape");
        c["at"] = json!([0, 0, 0]);
        let why = fails(&mut e, c);
        assert!(why.contains(says), "{bad}: {why}");
    }
    assert!(e.model.is_blank());
    let g = make(&mut e, json!({"cmd": "shape", "shape": "tube", "at": [0, 0, 0], "width": 0.02}));
    fails(&mut e, json!({"cmd": "rebuild", "group": g, "set": {"wall": 0.5}}));
    assert!(fails(&mut e, json!({"cmd": "rebuild", "group": g, "set": {"depth": 0.5}})).contains("no setting depth"));
    assert_eq!(ok(&mut e, json!({"cmd": "part_info", "group": g}))["edited"], false);
}

#[test]
fn sizes_survive_saving_and_opening_even_tipped_over() {
    let dir = std::env::temp_dir().join(format!("sc-shapes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.sketchcraft").to_string_lossy().to_string();
    let mut e = Engine::new();
    let g = make(&mut e, json!({"cmd": "shape", "shape": "wedge", "at": [0, 0, 0], "width": 0.02}));
    ok(&mut e, json!({"cmd": "rotate", "ids": [g], "center": [0, 0, 0], "axis": [1, 1, 0], "angle": 40}));
    ok(&mut e, json!({"cmd": "save", "path": path}));
    let mut e = Engine::new();
    ok(&mut e, json!({"cmd": "open", "path": path}));
    let r = ok(&mut e, json!({"cmd": "part_info", "group": g}));
    assert_eq!((&r["shape"], &r["edited"]), (&json!("wedge"), &json!(false)));
    std::fs::remove_dir_all(dir).ok();
}
