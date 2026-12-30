//! DXF layers keep what the drawing says about them (off, frozen, color, line weight, line type), blocks bring their
//! attribute text, and binary files read the same as text ones (#851).
use serde_json::{json, Value};
use sketchcraft::drafting::Keep;
use sketchcraft::model::Annotation;
use sketchcraft::Engine;

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{r}");
    r
}

type Pairs = Vec<(i32, String)>;

fn p(list: &[(i32, &str)]) -> Pairs {
    list.iter().map(|(c, v)| (*c, v.to_string())).collect()
}

fn text(ps: &Pairs) -> String {
    ps.iter().map(|(c, v)| format!("{c}\n{v}\n")).collect()
}

/// The same pairs as AutoCAD's binary DXF (`wide`: two-byte codes, as since R13).
fn binary(ps: &Pairs, wide: bool) -> Vec<u8> {
    let mut b = b"AutoCAD Binary DXF\r\n\x1a\0".to_vec();
    for (c, v) in ps {
        if wide {
            b.extend((*c as i16).to_le_bytes());
        } else if *c < 255 {
            b.push(*c as u8);
        } else {
            b.push(255);
            b.extend((*c as i16).to_le_bytes());
        }
        match c {
            10..=59 => b.extend(v.parse::<f64>().unwrap().to_le_bytes()),
            60..=79 | 370 => b.extend(v.parse::<i16>().unwrap().to_le_bytes()),
            90..=99 | 420 => b.extend(v.parse::<i32>().unwrap().to_le_bytes()),
            310 => b.extend([3, 0, 1, 2]),
            _ => {
                b.extend(v.as_bytes());
                b.push(0);
            }
        }
    }
    b
}

fn square(layer: &str, x: i32, size: i32) -> Pairs {
    let (a, b, s) = (x.to_string(), (x + size).to_string(), size.to_string());
    p(&[(0, "LWPOLYLINE"), (8, layer), (90, "4"), (70, "1"), (10, &a), (20, "0"), (10, &b), (20, "0"), (10, &b), (20, &s), (10, &a), (20, &s)])
}

fn drawing() -> Pairs {
    let mut d = p(&[(0, "SECTION"), (2, "HEADER"), (9, "$INSUNITS"), (70, "6"), (0, "ENDSEC"), (0, "SECTION"), (2, "TABLES")]);
    d.extend(p(&[(0, "TABLE"), (2, "LTYPE"), (0, "LTYPE"), (2, "Continuous"), (73, "0"), (0, "LTYPE"), (2, "CENTER2"), (73, "2"), (49, "1.0"), (49, "-0.5"), (0, "ENDTAB")]));
    d.extend(p(&[(0, "TABLE"), (2, "LAYER")]));
    d.extend(p(&[(0, "LAYER"), (2, "Walls"), (70, "0"), (62, "1"), (6, "Continuous"), (370, "50"), (310, "")]));
    d.extend(p(&[(0, "LAYER"), (2, "Axes"), (70, "0"), (62, "7"), (420, "1193046"), (6, "Center2"), (370, "-3")]));
    d.extend(p(&[(0, "LAYER"), (2, "OLD PLAN"), (70, "0"), (62, "-3"), (6, "Continuous")]));
    d.extend(p(&[(0, "LAYER"), (2, "Survey"), (70, "1"), (62, "7"), (6, "Continuous")]));
    d.extend(p(&[(0, "ENDTAB"), (0, "ENDSEC"), (0, "SECTION"), (2, "BLOCKS")]));
    d.extend(p(&[(0, "BLOCK"), (8, "0"), (2, "Door"), (10, "0"), (20, "0"), (30, "0"), (0, "LINE"), (8, "0"), (10, "0"), (20, "0"), (11, "0"), (21, "1"), (0, "ENDBLK"), (0, "ENDSEC")]));
    d.extend(p(&[(0, "SECTION"), (2, "ENTITIES")]));
    d.extend(square("Walls", 0, 10));
    // off, and inside the wall outline: it must not cut a hole there
    d.extend(square("Old Plan", 2, 3));
    d.extend(square("Survey", 5000, 900));
    d.extend(p(&[(0, "TEXT"), (8, "Survey"), (10, "5000"), (20, "0"), (1, "Benchmark")]));
    d.extend(p(&[(0, "LINE"), (8, "Axes"), (10, "0"), (20, "20"), (11, "9"), (21, "20")]));
    d.extend(p(&[(0, "INSERT"), (8, "Walls"), (66, "1"), (2, "Door"), (10, "12"), (20, "0")]));
    d.extend(p(&[(0, "ATTRIB"), (8, "Walls"), (10, "12"), (20, "1"), (1, "D-101"), (2, "NUMBER"), (70, "0")]));
    d.extend(p(&[(0, "ATTRIB"), (8, "Walls"), (10, "12"), (20, "1"), (1, "secret cost"), (2, "COST"), (70, "1"), (0, "SEQEND"), (0, "ENDSEC"), (0, "EOF")]));
    d
}

fn check(e: &Engine, r: &Value) {
    let m = &e.model;
    assert_eq!((r["hidden_layers"].as_u64(), r["hidden_labels"].as_u64(), r["skipped"].as_u64()), (Some(2), Some(1), Some(0)), "{r}");
    assert_eq!((m.tags["Walls"], m.tags["Axes"], m.tags["Old Plan"], m.tags["Survey"]), (true, true, false, false));
    assert_eq!(m.tag_colors["Walls"], [1.0, 0.0, 0.0]);
    assert_eq!(m.tag_colors["Axes"], [0x12, 0x34, 0x56].map(|x: u8| x as f32 / 255.0), "a true color beats the number");
    assert_eq!(m.tag_colors["Old Plan"], [0.0, 1.0, 0.0]);
    assert!(!m.tag_colors.contains_key("Survey"), "7 is black or white, not a color");
    let style = |t: &str| m.drafting.tag_styles.get(t).map(|k| if let Keep::Known(s) = k { (s.weight_mm, s.line.clone()) } else { panic!() });
    assert_eq!(style("Walls"), Some((0.5, String::new())));
    assert_eq!(style("Axes"), Some((0.0, "center".into())));
    assert_eq!(style("Survey"), None);
    let texts: Vec<&str> = m.annotations.iter().filter_map(|a| if let Annotation::Text { text, .. } = a { Some(text.as_str()) } else { None }).collect();
    assert_eq!(texts, ["D-101"]);
    // the wall outline is whole, and the view lands on what shows
    assert!(m.faces.values().all(|f| f.holes.is_empty()), "a hidden layer cuts nothing");
    assert!(r["focus"][1][0].as_f64().unwrap() < 20.0, "{r}");
}

#[test]
fn layers_keep_their_look_and_hidden_ones_stay_hidden() {
    let mut e = Engine::new();
    let r = run(&mut e, json!({"cmd": "import_dxf", "text": text(&drawing())}));
    check(&e, &r);
}

#[test]
fn a_binary_file_reads_the_same_and_a_cut_one_is_refused() {
    let d = sketchcraft::safety::TempDir::new("dxf-bin").unwrap();
    let f = d.path().join("a.dxf");
    for wide in [true, false] {
        let b = binary(&drawing(), wide);
        std::fs::write(&f, &b).unwrap();
        let mut e = Engine::new();
        let r = run(&mut e, json!({"cmd": "import_dxf", "path": f}));
        check(&e, &r);
        // cut anywhere: an error or a smaller drawing, never a panic
        for n in (0..b.len()).step_by(7) {
            std::fs::write(&f, &b[..n]).unwrap();
            let r = Engine::new().exec_json(&json!({"cmd": "import_dxf", "path": f}).to_string());
            assert!(!r["error"].as_str().unwrap_or("").contains("internal"), "{n}: {r}");
        }
    }
}

#[test]
fn a_tag_the_model_already_has_keeps_its_look() {
    let mut e = Engine::new();
    e.model.tags.insert("Survey".into(), true);
    e.model.tags.insert("Walls".into(), true);
    e.model.tag_colors.insert("Walls".into(), [0.0, 0.0, 1.0]);
    run(&mut e, json!({"cmd": "import_dxf", "text": text(&drawing())}));
    assert!(e.model.tags["Survey"]);
    assert_eq!(e.model.tag_colors["Walls"], [0.0, 0.0, 1.0]);
}

#[test]
fn numbered_colors_are_autocads() {
    let color = |n: i32| {
        let mut e = Engine::new();
        let mut d = p(&[(0, "SECTION"), (2, "TABLES"), (0, "LAYER"), (2, "L"), (70, "0"), (62, &n.to_string()), (0, "ENDSEC"), (0, "SECTION"), (2, "ENTITIES")]);
        d.extend(square("L", 0, 5));
        d.extend(p(&[(0, "ENDSEC"), (0, "EOF")]));
        run(&mut e, json!({"cmd": "import_dxf", "text": text(&d)}));
        e.model.tag_colors.get("L").map(|c| c.map(|x| (x * 255.0).round() as i32))
    };
    for (n, want) in [(10, [255, 0, 0]), (11, [255, 128, 128]), (30, [255, 128, 0]), (50, [255, 255, 0]), (90, [0, 255, 0]), (130, [0, 255, 255]), (170, [0, 0, 255]), (210, [255, 0, 255]), (94, [0, 128, 0]), (250, [51, 51, 51]), (255, [255, 255, 255])] {
        assert_eq!(color(n), Some(want), "{n}");
    }
    assert_eq!((color(7), color(256), color(999)), (None, None, None));
}
