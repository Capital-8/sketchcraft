//! Community models (#298): what is packed, what stays behind, and which submissions are refused.
use serde_json::{json, Value};
use sketchcraft::community::{check, CONSENT};
use sketchcraft::Engine;

fn ok(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{v}: {r}");
    r
}
fn no(e: &mut Engine, v: Value) -> String {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], false, "{v}: {r}");
    r["error"].as_str().unwrap().to_string()
}
fn boxed(e: &mut Engine, name: &str, at: [f64; 3]) -> Value {
    let g = ok(e, json!({"cmd": "begin_group", "name": name}))["group"].clone();
    let f = ok(e, json!({"cmd": "rect", "from": at, "to": [at[0] + 2., at[1] + 1., at[2]]}))["face"].clone();
    ok(e, json!({"cmd": "pushpull", "face": f, "distance": 0.5}));
    ok(e, json!({"cmd": "end_group"}));
    g
}
fn pack(e: &mut Engine, ids: Value) -> Value {
    ok(e, json!({"cmd": "community_pack", "ids": ids, "title": "Garden Bench!", "description": "Oak.", "by": "Pat", "consent": CONSENT}))
}
fn files(r: &Value) -> (String, String, String) {
    let f = |n: &str| r["files"][n].as_str().unwrap().to_string();
    (r["folder"].as_str().unwrap().to_string(), f("submission.json"), f("model.sketchcraft"))
}
fn problems(folder: &str, sub: &str, model: &str) -> Vec<String> {
    check(folder, sub.as_bytes(), model.as_bytes()).problems
}

#[test]
fn only_the_shape_goes_and_it_stands_at_the_origin() {
    let mut e = Engine::new();
    boxed(&mut e, "Seat", [30., 40., 5.]);
    let hidden = boxed(&mut e, "Secret room", [100., 0., 0.]);
    ok(&mut e, json!({"cmd": "hide", "ids": [hidden]}));
    let tagged = boxed(&mut e, "Tagged", [200., 0., 0.]);
    ok(&mut e, json!({"cmd": "tag", "ids": [tagged], "tag": "Client Smith"}));
    ok(&mut e, json!({"cmd": "tag_visible", "tag": "Client Smith", "visible": false}));
    e.model.plugin_data.insert("p".into(), "api key".into());
    e.model.location = Some(serde_json::from_value(json!({"lat": 41.97531, "lon": -87.6, "north": 0.0, "name": "Smith St"})).unwrap());
    e.model.environment = Some("studio".into());
    let before = serde_json::to_string(&e.model).unwrap();
    let r = pack(&mut e, json!([]));
    assert_eq!(serde_json::to_string(&e.model).unwrap(), before, "packing changes nothing");
    let (folder, sub, model) = files(&r);
    for word in ["Secret", "Smith", "api key", "41.97531", "studio", "Tagged"] {
        assert!(!model.contains(word) && !sub.contains(word), "{word} went along");
    }
    assert!(model.contains("Seat"));
    assert_eq!((&r["faces"], &r["size"]), (&json!(6), &json!([2.0, 1.0, 0.5])));
    assert!(r["left_out"]["hidden"].as_u64().unwrap() >= 2, "{r}");
    assert!(folder.starts_with("garden-bench-") && folder.len() == "garden-bench-".len() + 8, "{folder}");
    let m: sketchcraft::model::Model = serde_json::from_str(&model).unwrap();
    let (lo, hi) = m.world_bounds().unwrap();
    assert!((lo - glam::DVec3::new(-1., -0.5, 0.)).length() < 1e-9 && (hi - glam::DVec3::new(1., 0.5, 0.5)).length() < 1e-9, "{lo} {hi}");
    let c = check(&folder, sub.as_bytes(), model.as_bytes());
    assert_eq!(c.problems, Vec::<String>::new());
    assert!(["Garden Bench!", "Oak.", "Pat", "Seat"].iter().all(|n| c.names.contains(*n)), "{:?}", c.names);
}

#[test]
fn pictures_stay_behind_and_the_colour_goes() {
    let mut e = Engine::new();
    boxed(&mut e, "Seat", [0., 0., 0.]);
    let f = *e.model.faces.keys().next().unwrap();
    ok(&mut e, json!({"cmd": "paint", "ids": [f], "color": [1, 0, 0], "name": "Oak"}));
    let name = e.model.faces[&f].material.clone().unwrap();
    e.model.materials.get_mut(&name).unwrap().texture = Some(sketchcraft::model::Texture { data: "data:image/png;base64,AAAA".into(), width: 1., height: 1., project: None, origin: None });
    let r = pack(&mut e, json!([]));
    let (folder, sub, model) = files(&r);
    assert!(!model.contains("data:image") && model.contains(&name));
    assert_eq!(r["left_out"]["pictures"], 1);
    assert_eq!(problems(&folder, &sub, &model), Vec::<String>::new());
}

/// A picture `w` x `h` as a data URL, coloured by `f(x, y)`.
fn picture(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> String {
    use base64::Engine as _;
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(w, h, |x, y| image::Rgb(f(x, y))).write_to(&mut png, image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png.into_inner()))
}

/// One 1 x 1 m square on the ground wearing `data`, laid once across it.
fn pictured(e: &mut Engine, data: String) -> u32 {
    let f = ok(e, json!({"cmd": "rect", "from": [0, 0, 0], "to": [1, 1, 0]}))["face"].as_u64().unwrap() as u32;
    ok(e, json!({"cmd": "paint", "ids": [f], "color": [1, 1, 1], "name": "Leather"}));
    let name = e.model.faces[&f].material.clone().unwrap();
    e.model.materials.get_mut(&name).unwrap().texture = Some(sketchcraft::model::Texture { data, width: 1., height: 1., project: None, origin: None });
    let uv = e.model.faces[&f].outer.iter().map(|v| e.model.vertices[v].p).map(|p| [p.x as f32, p.y as f32]).collect();
    e.model.faces.get_mut(&f).unwrap().uv = Some(sketchcraft::model::FaceUv { outer: uv, holes: vec![] });
    f
}

#[test]
fn a_pictures_colours_go_at_the_corners() {
    let mut e = Engine::new();
    // brown on the left, black on the right
    pictured(&mut e, picture(64, 64, |x, _| if x < 32 { [150, 75, 0] } else { [0, 0, 0] }));
    let r = pack(&mut e, json!([]));
    let (folder, sub, model) = files(&r);
    assert!(!model.contains("data:image"));
    assert_eq!(problems(&folder, &sub, &model), Vec::<String>::new(), "it passes the check, packed again");
    let m: sketchcraft::model::Model = serde_json::from_str(&model).unwrap();
    let f = m.faces.values().next().unwrap();
    assert_eq!(m.materials[f.material.as_ref().unwrap()].color, [1.0; 3], "nothing darkens the colours");
    for (v, c) in f.outer.iter().zip(&f.vcol.as_ref().unwrap().outer) {
        // sRGB 150, 75, 0 is 0.305, 0.071, 0 of the light
        if m.vertices[v].p.x < 0.0 {
            assert!(c[0] > 0.24 && c[0] <= 0.306 && (c[1] / c[0] - 0.232).abs() < 0.02 && c[2] == 0.0, "{c:?}");
        } else {
            assert!(c[0] < 0.07, "{c:?}");
        }
        assert_eq!(c[3], 1.0);
    }
    // and it is drawn brown, about as the picture is
    let png = image::load_from_memory(&sketchcraft::community::picture(&m, 200).unwrap()).unwrap().to_rgb8();
    assert!(png.pixels().any(|p| p[0] > 110 && p[0] < 165 && p[1] < 95 && p[2] < 40), "no brown in it");
}

#[test]
fn a_repeating_picture_gives_its_average_and_paint_on_top_stays() {
    let mut e = Engine::new();
    // a fine chequer of white and black
    let f = pictured(&mut e, picture(64, 64, |x, y| if (x + y) % 2 == 0 { [255; 3] } else { [0; 3] }));
    ok(&mut e, json!({"cmd": "vertex_paint", "faces": [f], "color": [1, 0, 0]}));
    let (_, _, model) = files(&pack(&mut e, json!([])));
    let m: sketchcraft::model::Model = serde_json::from_str(&model).unwrap();
    for c in &m.faces.values().next().unwrap().vcol.as_ref().unwrap().outer {
        assert!((c[0] - 0.5).abs() < 0.12 && c[1] == 0.0 && c[2] == 0.0, "{c:?}");
    }
}

#[test]
fn too_many_faces_says_how_many_it_may_keep() {
    let mut e = Engine::new();
    let g = boxed(&mut e, "Seat", [0., 0., 0.]);
    ok(&mut e, json!({"cmd": "make_component", "ids": [g], "name": "Seat"}));
    let (&id, one) = e.model.instances.iter().next().unwrap();
    let one = one.clone();
    for i in 0..3400u32 {
        e.model.instances.insert(id + 1 + i, one.clone());
    }
    e.model.next_id = id + 3500;
    let r = ok(&mut e, json!({"cmd": "community_preview"}));
    assert_eq!((&r["too_heavy"]["faces"], &r["too_heavy"]["most"]), (&json!(20_406), &json!(20_000)), "{r}");
    assert!(no(&mut e, json!({"cmd": "community_pack", "title": "Bench", "by": "Pat", "consent": CONSENT})).contains("20406 faces"));
}

#[test]
fn one_group_or_a_component_of_components_can_go_alone() {
    let mut e = Engine::new();
    let a = boxed(&mut e, "Leg", [5., 5., 0.]);
    boxed(&mut e, "Neighbour", [50., 0., 0.]);
    let leg = ok(&mut e, json!({"cmd": "make_component", "ids": [a], "name": "Leg"}))["instance"].clone();
    let top = boxed(&mut e, "Top", [5., 5., 1.]);
    ok(&mut e, json!({"cmd": "set_parent", "ids": [leg], "parent": top}));
    let table = ok(&mut e, json!({"cmd": "make_component", "ids": [top], "name": "Table"}))["instance"].clone();
    let r = pack(&mut e, json!([table]));
    let (folder, sub, model) = files(&r);
    assert!(model.contains("Leg") && !model.contains("Neighbour"));
    assert_eq!(r["faces"], 12);
    assert_eq!(problems(&folder, &sub, &model), Vec::<String>::new());
}

#[test]
fn it_needs_consent_a_title_a_name_and_a_shape() {
    let mut e = Engine::new();
    let cmd = |title: &str, by: &str, consent: &str| json!({"cmd": "community_pack", "title": title, "by": by, "consent": consent});
    assert!(no(&mut e, cmd("Bench", "Pat", CONSENT)).contains("no shape"));
    boxed(&mut e, "Seat", [0., 0., 0.]);
    assert!(no(&mut e, cmd("Bench", "Pat", "yes")).contains("public domain"));
    assert!(no(&mut e, cmd(" ", "Pat", CONSENT)).contains("a title"));
    assert!(no(&mut e, cmd("Bench", "", CONSENT)).contains("a name"));
    assert!(no(&mut e, cmd(&"x".repeat(61), "Pat", CONSENT)).contains("60"));
    ok(&mut e, cmd("Bench", "Pat", CONSENT));
    let p = ok(&mut e, json!({"cmd": "community_preview"}));
    assert!(p["picture"].as_str().unwrap().starts_with("data:image/png;base64,") && p["consent"] == CONSENT, "{}", p["consent"]);
}

#[test]
fn a_changed_submission_is_refused() {
    let mut e = Engine::new();
    boxed(&mut e, "Seat", [3., 3., 3.]);
    let (folder, sub, model) = files(&pack(&mut e, json!([])));
    let bad = |folder: &str, sub: &str, model: &str, want: &str| {
        let p = problems(folder, sub, model);
        assert!(p.iter().any(|x| x.contains(want)), "{want}: {p:?}");
    };
    // something more in the model: a field the app doesn't know, one it leaves out, one inside a group
    bad(&folder, &sub, &model.replacen('{', r#"{"note":"hidden text","#, 1), "doesn't know");
    for extra in [r#""plugin_data":{"p":"x"},"#] {
        bad(&folder, &sub, &model.replacen('{', &format!("{{{extra}"), 1), "something in it");
    }
    bad(&folder, &sub, &model.replacen(r#""tags":{}"#, r#""tags":{"Smith":true}"#, 1), "something in it");
    bad(&folder, &sub, &model.replacen(r#""name":"Seat""#, r#""name":"Seat","locked":true"#, 1), "something in it");
    bad(&folder, &sub, "not json", "isn't a SketchCraft file");
    // the record
    bad(&folder, &sub.replace("public domain", "domain"), &model, "agreement");
    bad(&folder, &sub.replace("\"faces\": 6", "\"faces\": 5"), &model, "doesn't describe");
    bad(&folder, &sub.replacen('{', "{\"url\": \"http://x\",", 1), &model, "doesn't describe");
    bad(&folder, &sub.replace("Pat", "P\u{202e}at"), &model, "doesn't describe");
    bad("../../evil", &sub, &model, "should be");
    bad(&folder, &sub, &model.replacen("Seat", "Sofa", 1), "doesn't describe");
    bad(&folder, &sub, &" ".repeat(9 << 20), "too big");
}

#[test]
fn the_picture_has_the_whole_model_in_it_whatever_its_size() {
    for [x, y, z] in [[6.0, 0.5, 0.0], [0.5, 6.0, 0.0], [0.002, 0.001, 0.0], [0.3, 0.2, 0.0], [150.0, 100.0, 0.0], [2.0, 2.0, 9.0]] {
        let mut e = sketchcraft::Engine::default();
        for c in [serde_json::json!({"cmd": "rect", "from": [3, 3, 0], "to": [3.0 + x, 3.0 + y, 0]}), serde_json::json!({"cmd": "rect", "from": [3, 3, z], "to": [3.0 + x, 3.0 + y, z]})] {
            e.exec(serde_json::from_value(c).unwrap());
        }
        let p = sketchcraft::community::pack(&e.model, &[]).unwrap();
        let img = image::load_from_memory(&sketchcraft::community::picture(&p.model, 240).unwrap()).unwrap().to_rgb8();
        let inked = |x: u32, y: u32| img.get_pixel(x, y).0.iter().any(|c| *c < 200);
        let edge = (0..240).filter(|&i| inked(i, 0) || inked(i, 239) || inked(0, i) || inked(239, i)).count();
        let all = (0..240 * 240).filter(|i| inked(i % 240, i / 240)).count();
        assert!(edge == 0 && all > 60, "{x} x {y} x {z}: {edge} at the edge, {all} in all");
    }
}

#[test]
fn hidden_lines_stay_behind_unless_they_are_a_side_of_what_is_sent() {
    let mut e = Engine::new();
    let g = boxed(&mut e, "Seat", [0., 0., 0.]);
    // a hidden line of its own, in the group and in a component: what it draws could be anything
    for _ in 0..2 {
        let (a, b) = (e.model.next_id, e.model.next_id + 1);
        let group = serde_json::from_value(g.clone()).unwrap();
        for (id, x) in [(a, 0.123), (b, 0.456)] {
            e.model.vertices.insert(id, sketchcraft::model::Vertex { p: glam::DVec3::new(x, 0.2, 0.1), group });
        }
        e.model.edges.insert(b + 1, sketchcraft::model::Edge { a, b, group, hidden: true, ..Default::default() });
        e.model.next_id = b + 2;
    }
    let side = *e.model.edges.iter().find(|(_, x)| !x.hidden).unwrap().0;
    e.model.edges.get_mut(&side).unwrap().hidden = true;
    for step in ["a group", "a component"] {
        let r = pack(&mut e, json!([]));
        // (making a component joins the two lines, which are the same)
        assert!(r["left_out"]["hidden"].as_u64() >= Some(1), "{step}: {r}");
        let (folder, sub, model) = files(&r);
        assert!(!model.contains("0.123") && !model.contains("0.456"), "{step}");
        assert!(step == "a component" || model.contains("\"hidden\":true"), "{step}: the side keeps its flag");
        assert!(problems(&folder, &sub, &model).is_empty(), "{step}");
        if step == "a group" {
            ok(&mut e, json!({"cmd": "make_component", "ids": [g], "name": "Bench"}));
            assert_eq!(e.model.definitions.len(), 1);
        }
    }
}

#[test]
fn soft_lines_that_belong_to_nothing_stay_behind() {
    let mut e = Engine::new();
    boxed(&mut e, "Seat", [0., 0., 0.]);
    let g = ok(&mut e, json!({"cmd": "begin_group", "name": "Post"}))["group"].clone();
    let f = ok(&mut e, json!({"cmd": "circle", "center": [3, 0, 0], "radius": 0.2, "segments": 24}))["face"].clone();
    ok(&mut e, json!({"cmd": "pushpull", "face": f, "distance": 1}));
    ok(&mut e, json!({"cmd": "end_group"}));
    let soft = |r: &Value| files(r).2.matches("\"soft\":true").count();
    let r = pack(&mut e, json!([]));
    let whole = soft(&r);
    assert!(whole >= 24 && r["left_out"]["hidden"].is_null(), "{whole}: {}", r["left_out"]);
    // its faces gone, the soft lines between them are still there, and nobody can see them
    let group: u32 = serde_json::from_value(g).unwrap();
    let faces: Vec<_> = e.model.faces.iter().filter(|(_, f)| f.group == Some(group)).map(|(k, _)| *k).collect();
    for f in faces {
        e.model.faces.remove(&f);
    }
    let r = pack(&mut e, json!([]));
    assert_eq!(soft(&r), 0);
    assert!(r["left_out"]["hidden"].as_u64() >= Some(24), "{}", r["left_out"]);
}

#[test]
fn the_person_sees_every_name_that_goes_along() {
    let mut e = Engine::new();
    let g = boxed(&mut e, "Smith kitchen", [0., 0., 0.]);
    ok(&mut e, json!({"cmd": "material", "name": "Client oak", "color": [0.5, 0.4, 0.3]}));
    ok(&mut e, json!({"cmd": "paint", "ids": [g], "material": "Client oak"}));
    let names = ok(&mut e, json!({"cmd": "community_preview", "ids": []}))["names"].clone();
    assert_eq!(names, json!(["Client oak", "Smith kitchen"]));
    let (folder, sub, model) = files(&pack(&mut e, json!([])));
    let said = check(&folder, sub.as_bytes(), model.as_bytes());
    assert!(said.problems.is_empty() && names.as_array().unwrap().iter().all(|n| said.names.contains(n.as_str().unwrap())), "{:?}", said.names);
}

#[test]
fn a_key_said_twice_is_refused() {
    let mut e = Engine::new();
    boxed(&mut e, "Seat", [0., 0., 0.]);
    let (folder, sub, model) = files(&pack(&mut e, json!([])));
    let twice = |text: &str, key: &str| {
        let at = text.find(&format!("\"{key}\"")).unwrap_or_else(|| panic!("no {key}"));
        format!("{}\"{key}\": null, {}", &text[..at], &text[at..])
    };
    for (s, m) in [(twice(&sub, "title"), model.clone()), (sub.clone(), twice(&model, "name")), (sub.clone(), twice(&model, "groups"))] {
        assert!(problems(&folder, &s, &m)[0].contains("twice"), "{:?}", problems(&folder, &s, &m));
    }
}
