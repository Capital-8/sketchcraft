//! export_stl and export_3mf with `only` (#1019): one part of a model for the printer.
use serde_json::{json, Value};
use sketchcraft::Engine;
use std::io::Read;

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{v} -> {r}");
    r
}
fn boxed(e: &mut Engine, name: &str, x: f64) -> u64 {
    let g = run(e, json!({"cmd": "begin_group", "name": name}))["group"].as_u64().unwrap();
    let f = run(e, json!({"cmd": "rect", "from": [x, 0, 0], "to": [x + 2.0, 2, 0]}))["face"].clone();
    run(e, json!({"cmd": "pushpull", "face": f, "distance": 2}));
    run(e, json!({"cmd": "end_group"}));
    g
}
/// Lowest and highest x in a binary STL.
fn span(path: &str) -> (f32, f32) {
    let b = std::fs::read(path).unwrap();
    let xs: Vec<f32> = b[84..].chunks(50).flat_map(|t| [12, 24, 36].map(|o| f32::from_le_bytes(t[o..o + 4].try_into().unwrap()))).collect();
    (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max))
}

#[test]
fn only_the_picked_part_is_written_at_its_real_size() {
    let dir = std::env::temp_dir().join(format!("sc-print-only-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |n: &str| dir.join(n).to_string_lossy().to_string();
    let mut e = Engine::new();
    let crate_ = boxed(&mut e, "Crate", 0.0);
    let barrel = boxed(&mut e, "Barrel", 10.0);
    let placed = run(&mut e, json!({"cmd": "make_component", "ids": [barrel], "name": "Barrel"}))["instance"].as_u64().unwrap();
    // an open sheet beside them: the whole model is not solid, each box is
    let sheet = run(&mut e, json!({"cmd": "rect", "from": [20, 0, 0], "to": [22, 2, 0]}))["face"].as_u64().unwrap();
    let mut stl = |n: &str, only: Value| run(&mut e, json!({"cmd": "export_stl", "path": path(n), "scale": 1000, "only": only}))["triangles"].as_u64().unwrap();
    assert_eq!((stl("all.stl", json!([])), stl("a.stl", json!([crate_])), stl("b.stl", json!([placed])), stl("ab.stl", json!([crate_, placed]))), (26, 12, 12, 24));
    assert_eq!((span(&path("a.stl")), span(&path("b.stl"))), ((0.0, 2000.0), (10_000.0, 12_000.0)));
    let mut mf = |n: &str, only: Value| {
        let r = run(&mut e, json!({"cmd": "export_3mf", "path": path(n), "only": only}));
        (r["objects"].as_u64().unwrap(), r["triangles"].as_u64().unwrap(), r["solid"].as_bool().unwrap())
    };
    assert_eq!(mf("all.3mf", json!([])), (3, 26, false));
    assert_eq!(mf("a.3mf", json!([crate_])), (1, 12, true));
    assert_eq!(mf("b.3mf", json!([placed])), (1, 12, true));
    assert_eq!(mf("s.3mf", json!([crate_, sheet])), (2, 14, false));
    let mut xml = String::new();
    zip::ZipArchive::new(std::fs::File::open(path("b.3mf")).unwrap()).unwrap().by_name("3D/3dmodel.model").unwrap().read_to_string(&mut xml).unwrap();
    assert!(xml.contains("Barrel") && !xml.contains("Crate"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn some_of_a_boxs_faces_are_not_solid_and_nothing_to_see_is_refused() {
    let dir = std::env::temp_dir().join(format!("sc-print-only-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |n: &str| dir.join(n).to_string_lossy().to_string();
    let mut e = Engine::new();
    let g = boxed(&mut e, "Crate", 0.0);
    let faces: Vec<u32> = e.model.faces.keys().copied().collect();
    assert_eq!(run(&mut e, json!({"cmd": "export_3mf", "path": path("some.3mf"), "only": faces[..5]}))["solid"], false);
    assert_eq!(run(&mut e, json!({"cmd": "export_3mf", "path": path("each.3mf"), "only": faces}))["solid"], true);
    run(&mut e, json!({"cmd": "hide", "ids": [g]}));
    for (cmd, only, why) in [("export_stl", g, "nothing to export"), ("export_3mf", g, "nothing to export"), ("export_stl", 987_654, "987654"), ("export_3mf", 987_654, "987654")] {
        let r = e.exec_json(&json!({"cmd": cmd, "path": path("x"), "only": [only]}).to_string());
        assert!(r["ok"] == false && r["error"].as_str().unwrap().contains(why), "{cmd} {r}");
    }
    assert!(!dir.join("x").exists(), "nothing is written");
    std::fs::remove_dir_all(dir).ok();
}
