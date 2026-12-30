//! OBJ import brings the materials of its .mtl (see-through, finish, glow) and their pictures, placed as the file says (#851).
use serde_json::{json, Value};
use sketchcraft::model::{Face, Material, Model};
use sketchcraft::Engine;
use std::path::Path;

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{v} -> {r}");
    r
}

fn png(seed: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(8, 8, |x, y| image::Rgb([(x * 30) as u8, (y * 30) as u8, seed]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

const SQUARE: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 2 0\nvt 2 3\nvt 0 3\n";

/// Import `obj` with `mtl` from `dir` (Z up), and the component it made.
fn import(e: &mut Engine, dir: &Path, mtl: &str, obj: &str) -> (Value, Model) {
    std::fs::write(dir.join("a.mtl"), mtl).unwrap();
    std::fs::write(dir.join("a.obj"), format!("mtllib a.mtl\n{obj}")).unwrap();
    let r = run(e, json!({"cmd": "import_obj", "path": dir.join("a.obj"), "up": "z"}));
    let def = &e.model.definitions[&(r["component"].as_u64().unwrap() as u32)];
    (r, (*def.model).clone())
}

fn only(m: &Model) -> (&Face, &Material) {
    let f = m.faces.values().next().unwrap();
    (f, &m.materials[f.material.as_ref().unwrap()])
}

/// Each corner's point (in centimetres) and place in the picture.
fn places(m: &Model, f: &Face) -> Vec<([i32; 2], [f32; 2])> {
    let mut v: Vec<_> = f.outer.iter().zip(&f.uv.as_ref().expect("the face has places").outer).map(|(id, uv)| { let p = m.vertices[id].p; ([(p.x * 100.0).round() as i32, (p.y * 100.0).round() as i32], *uv) }).collect();
    v.sort_by_key(|x| x.0);
    v
}

#[test]
fn a_picture_lands_where_the_file_says() {
    let d = sketchcraft::safety::TempDir::new("obj-mat").unwrap();
    std::fs::create_dir(d.path().join("my textures")).unwrap();
    std::fs::write(d.path().join("my textures/brick wall.png"), png(1)).unwrap();
    std::fs::write(d.path().join("bumps.png"), png(2)).unwrap();
    let mtl = "newmtl Brick\nKd 0.5 0.5 0.5\nPr 0.7\nPm 0.1\nmap_Kd my textures/brick wall.png\nnorm -bm 2 bumps.png\n";
    let (r, m) = import(&mut Engine::new(), d.path(), mtl, &format!("{SQUARE}usemtl Brick\nf 1/1 2/2 3/3 4/4\n"));
    assert!(r.get("skipped_pictures").is_none(), "{r}");
    let (f, mat) = only(&m);
    assert!(mat.texture.as_ref().unwrap().data.starts_with("data:image/png;base64,"));
    assert_eq!((mat.roughness, mat.metalness), (Some(0.7), Some(0.1)));
    let maps = mat.maps.as_ref().unwrap();
    assert!(maps.normal.is_some() && maps.roughness.is_none());
    assert_eq!(maps.normal_strength, 2.0);
    assert_eq!(places(&m, f), [([0, 0], [0.0, 0.0]), ([0, 100], [0.0, 3.0]), ([100, 0], [2.0, 0.0]), ([100, 100], [2.0, 3.0])]);
}

#[test]
fn a_repeated_picture_and_places_counted_from_the_end() {
    let d = sketchcraft::safety::TempDir::new("obj-mat").unwrap();
    std::fs::write(d.path().join("t.png"), png(1)).unwrap();
    let (_, m) = import(&mut Engine::new(), d.path(), "newmtl a\nmap_Kd -clamp off -s 2 4 1 -o 0.5 0 t.png\n", &format!("{SQUARE}usemtl a\nf 1/-4 2/-3 3/-2 4/-1\n"));
    assert_eq!(places(&m, only(&m).0), [([0, 0], [0.5, 0.0]), ([0, 100], [0.5, 12.0]), ([100, 0], [4.5, 0.0]), ([100, 100], [4.5, 12.0])]);
}

#[test]
fn see_through_glow_and_shininess() {
    let d = sketchcraft::safety::TempDir::new("obj-mat").unwrap();
    let mut look = |mtl: &str| only(&import(&mut Engine::new(), d.path(), &format!("newmtl a\n{mtl}"), &format!("{SQUARE}usemtl a\nf 1 2 3 4\n")).1).1.clone();
    assert_eq!(look("Kd 1 0 0\nd 0.25\n").opacity, 0.25);
    assert_eq!(look("Tr 0.25\n").opacity, 0.75);
    assert_eq!(look("Tr 0.9\nd 0.4\n").opacity, 0.4, "d says it when both are there");
    assert_eq!(look("d 0.4\nTr 0.9\n").opacity, 0.4);
    assert_eq!(look("d 0\n").opacity, 1.0, "never wholly invisible");
    assert_eq!(look("Ke 0 0 0\n").emission, None);
    assert_eq!(look("Ke 2 5 1\n").emission, Some(5.0));
    assert!((look("Ns 250\n").roughness.unwrap() - 0.5).abs() < 1e-6);
    assert_eq!(look("Ns 250\nPr 0.9\n").roughness, Some(0.9));
    assert_eq!(look("Kd nan 0 inf\nd nan\nPr nan\nNs nan\n").opacity, 1.0);
}

#[test]
fn pictures_come_only_from_the_files_own_folder_and_the_reply_says_what_is_missing() {
    let d = sketchcraft::safety::TempDir::new("obj-mat").unwrap();
    let inside = d.path().join("in");
    std::fs::create_dir(&inside).unwrap();
    std::fs::write(d.path().join("out.png"), png(1)).unwrap();
    std::fs::write(inside.join("here.png"), png(1)).unwrap();
    std::fs::write(inside.join("notes.png"), "not a picture").unwrap();
    let outside = d.path().join("out.png");
    let mut names = vec!["../out.png".to_string(), "x/../../out.png".into(), "..\\out.png".into(), outside.to_string_lossy().into_owned(), "gone.png".into(), "notes.png".into(), ".".into()];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, inside.join("link.png")).unwrap();
        names.push("link.png".into());
    }
    for n in names {
        let (r, m) = import(&mut Engine::new(), &inside, &format!("newmtl a\nKd 1 0 0\nmap_Kd {n}\n"), &format!("{SQUARE}usemtl a\nf 1/1 2/2 3/3 4/4\n"));
        let (f, mat) = only(&m);
        assert!(mat.texture.is_none() && f.uv.is_none(), "{n}");
        assert_eq!(mat.color, [1.0, 0.0, 0.0]);
        assert_eq!(r["skipped_pictures"].as_array().map(|a| a.len()), Some(1), "{n}: {r}");
    }
    // a full path from the computer it was made on: the picture of that name beside the file
    let (_, m) = import(&mut Engine::new(), &inside, "newmtl a\nmap_Kd C:\\Users\\me\\here.png\n", &format!("{SQUARE}usemtl a\nf 1/1 2/2 3/3 4/4\n"));
    assert!(only(&m).1.texture.is_some());
}

#[test]
fn two_files_with_different_materials_of_one_name_keep_both() {
    let d = sketchcraft::safety::TempDir::new("obj-mat").unwrap();
    let mut e = Engine::new();
    let obj = format!("{SQUARE}usemtl Material\nf 1 2 3 4\n");
    let name = |m: &Model| only(m).0.material.clone().unwrap();
    let red = import(&mut e, d.path(), "newmtl Material\nKd 1 0 0\n", &obj).1;
    let blue = import(&mut e, d.path(), "newmtl Material\nKd 0 0 1\n", &obj).1;
    let again = import(&mut e, d.path(), "newmtl Material\nKd 1 0 0\n", &obj).1;
    assert_eq!((name(&red), name(&blue), name(&again)), ("obj:Material".into(), "obj:Material 2".into(), "obj:Material".into()));
    assert_eq!(e.model.materials["obj:Material"].color, [1.0, 0.0, 0.0]);
    assert_eq!(e.model.materials["obj:Material 2"].color, [0.0, 0.0, 1.0]);
}

#[test]
fn a_textured_box_comes_back_from_its_own_export() {
    use base64::Engine as _;
    let d = sketchcraft::safety::TempDir::new("obj-mat").unwrap();
    let mut e = Engine::new();
    let f = run(&mut e, json!({"cmd": "rect", "from": [0, 0, 0], "to": [1, 2, 0]}))["face"].clone();
    run(&mut e, json!({"cmd": "pushpull", "face": f, "distance": 3.0}));
    let data = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png(9)));
    run(&mut e, json!({"cmd": "texture", "name": "Brick", "data": data, "width": 0.5, "height": 0.25}));
    let all: Vec<u32> = e.model.faces.keys().copied().collect();
    run(&mut e, json!({"cmd": "paint", "ids": all, "material": "Brick"}));
    run(&mut e, json!({"cmd": "export_obj", "path": d.path().join("box.obj")}));
    let mut back = Engine::new();
    let r = run(&mut back, json!({"cmd": "import_obj", "path": d.path().join("box.obj")}));
    assert!(r.get("skipped_pictures").is_none(), "{r}");
    let def = &back.model.definitions[&(r["component"].as_u64().unwrap() as u32)].model;
    assert!(!def.faces.is_empty());
    for f in def.faces.values() {
        let mat = &def.materials[f.material.as_ref().unwrap()];
        assert_eq!(mat.texture.as_ref().unwrap().data, data);
        // the picture is as big as it was: half a metre across, a quarter high
        let (uv, n) = (&f.uv.as_ref().unwrap().outer, f.outer.len());
        for i in 0..n {
            let j = (i + 1) % n;
            let long = def.vertices[&f.outer[i]].p.distance(def.vertices[&f.outer[j]].p);
            let (du, dv) = ((uv[j][0] - uv[i][0]) as f64 * 0.5, (uv[j][1] - uv[i][1]) as f64 * 0.25);
            assert!((du.hypot(dv) - long).abs() < 1e-3, "{du} {dv} for {long}");
        }
    }
}
