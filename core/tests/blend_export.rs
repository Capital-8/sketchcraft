//! Export to Blender laid out as the model is (#1067). The tree .glb is checked everywhere; the real .blend is built
//! only where Blender is installed (skipped, with a note, elsewhere).

use serde_json::{json, Value};
use sketchcraft::Engine;

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{v} -> {r}");
    r
}

fn boxed(e: &mut Engine, at: [f64; 3], name: &str) -> u64 {
    let f = run(e, json!({"cmd":"rect","from":at,"to":[at[0] + 0.5, at[1] + 0.5, at[2]]}))["face"].clone();
    run(e, json!({"cmd":"pushpull","face":f,"distance":0.5,"toward":[0,0,1]}));
    let faces: Vec<u64> = e.model.faces.iter().filter(|(_, x)| x.group.is_none()).map(|(id, _)| *id as u64).collect();
    run(e, json!({"cmd":"group","ids":faces,"name":name}))["group"].as_u64().unwrap()
}

/// A house group holding a wall group and 20 chairs (one component), the chairs tagged "Furniture".
fn scene(e: &mut Engine) -> Vec<u64> {
    run(e, json!({"cmd":"new"}));
    let wall = boxed(e, [0.0, 0.0, 0.0], "Wall");
    let chair = boxed(e, [5.0, 0.0, 0.0], "Chair seat");
    let first = run(e, json!({"cmd":"make_component","ids":[chair],"name":"Chair"}))["instance"].as_u64().unwrap();
    let row = run(e, json!({"cmd":"array","ids":[first],"by":[1.0, 0.0, 0.0],"count":19}));
    let mut chairs: Vec<u64> = row["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    chairs.push(first);
    run(e, json!({"cmd":"tag","ids":chairs,"tag":"Furniture"}));
    let mut all = chairs.clone();
    all.push(wall);
    run(e, json!({"cmd":"group","ids":all,"name":"House"}));
    chairs
}

fn glb_json(path: &std::path::Path) -> Value {
    let bytes = std::fs::read(path).unwrap();
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + len]).unwrap()
}

#[test]
fn the_tree_glb_keeps_groups_shares_component_meshes_and_carries_tags() {
    let mut e = Engine::default();
    let chairs = scene(&mut e);
    assert_eq!(chairs.len(), 20);
    let dir = std::env::temp_dir().join(format!("sc-blend-tree-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tree.glb");
    sketchcraft::export::write_glb_tree(&e.model, &path.to_string_lossy()).unwrap();
    let doc = glb_json(&path);
    let nodes = doc["nodes"].as_array().unwrap();
    let named = |n: &str| nodes.iter().filter(|x| x["name"] == n).collect::<Vec<_>>();

    // one top node, the house, with the wall and the 20 chairs under it
    let roots = doc["scenes"][0]["nodes"].as_array().unwrap();
    assert_eq!(roots.len(), 1, "{roots:?}");
    let house = &nodes[roots[0].as_u64().unwrap() as usize];
    assert_eq!(house["name"], "House");
    assert!(house.get("mesh").is_none(), "the house has no faces of its own");
    assert_eq!(house["children"].as_array().unwrap().len(), 21);
    assert_eq!(named("Wall").len(), 1);

    // every chair is its own node, placed by its matrix, all sharing one mesh named after the component
    let chair_nodes = named("Chair");
    assert_eq!(chair_nodes.len(), 20);
    let meshes: std::collections::BTreeSet<u64> = chair_nodes.iter().map(|n| n["mesh"].as_u64().unwrap()).collect();
    assert_eq!(meshes.len(), 1, "the copies share one mesh");
    assert_eq!(doc["meshes"][*meshes.iter().next().unwrap() as usize]["name"], "Chair");
    assert!(chair_nodes.iter().filter(|n| n.get("matrix").is_some()).count() >= 19, "each copy is placed by its own matrix");
    assert!(chair_nodes.iter().all(|n| n["extras"]["sketchcraft_tag"] == "Furniture"));
    // 1 wall mesh + 1 shared chair mesh
    assert_eq!(doc["meshes"].as_array().unwrap().len(), 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_copy_is_where_it_was_in_the_model() {
    // the matrix turns SketchCraft's Z up into glTF's Y up: the copies stay 1 m apart along x, in a row on the ground
    let mut e = Engine::default();
    scene(&mut e);
    let dir = std::env::temp_dir().join(format!("sc-blend-where-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tree.glb");
    sketchcraft::export::write_glb_tree(&e.model, &path.to_string_lossy()).unwrap();
    let doc = glb_json(&path);
    let xs: Vec<f64> = doc["nodes"].as_array().unwrap().iter().filter(|n| n["name"] == "Chair").map(|n| n["matrix"].as_array().map_or(0.0, |m| m[12].as_f64().unwrap())).collect();
    let mut xs = xs;
    xs.sort_by(f64::total_cmp);
    for (k, x) in xs.iter().enumerate() {
        assert!((x - xs[0] - k as f64).abs() < 1e-6, "{xs:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_blend_is_built_when_blender_is_here() {
    let Some(blender) = sketchcraft::blender::find(None) else {
        eprintln!("no Blender on this machine: the .blend build is not checked here");
        return;
    };
    let mut e = Engine::default();
    scene(&mut e);
    let dir = std::env::temp_dir().join(format!("sc-blend-real-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("house.blend");
    let r = run(&mut e, json!({"cmd":"export_blend","path":out,"blender":blender}));
    assert!(out.is_file());
    // 20 chairs + wall + house; the chairs share one mesh; one collection for the Furniture tag
    assert_eq!(r["objects"], 22, "{r}");
    assert_eq!(r["shared_meshes"], 1, "{r}");
    assert_eq!(r["collections"], 1, "{r}");
    // SC_KEEP_BLEND=/some/file.blend keeps a copy to open in Blender
    if let Some(keep) = std::env::var_os("SC_KEEP_BLEND") {
        std::fs::copy(&out, keep).unwrap();
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn counts_are_read_from_blenders_output() {
    let r = sketchcraft::blender::read_blend_counts("noise\nSKETCHCRAFT: objects 22 meshes 2 shared 1 collections 1\nSKETCHCRAFT: saved x");
    assert_eq!((r.objects, r.meshes, r.shared, r.collections), (22, 2, 1, 1));
}

#[test]
fn groups_and_components_inside_a_component_stay_nested() {
    // a Table component: a Top group and four copies of a Leg component; three Tables
    let mut e = Engine::default();
    run(&mut e, json!({"cmd":"new"}));
    let leg = boxed(&mut e, [0.0, 0.0, 0.0], "Leg body");
    let leg = run(&mut e, json!({"cmd":"make_component","ids":[leg],"name":"Leg"}))["instance"].as_u64().unwrap();
    let more = run(&mut e, json!({"cmd":"array","ids":[leg],"by":[1.0, 0.0, 0.0],"count":3}));
    let mut parts: Vec<u64> = more["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    parts.push(leg);
    parts.push(boxed(&mut e, [0.0, 0.0, 1.0], "Top"));
    let table = run(&mut e, json!({"cmd":"make_component","ids":parts,"name":"Table"}));
    let table = table["instance"].as_u64().unwrap_or_else(|| panic!("{table}"));
    run(&mut e, json!({"cmd":"array","ids":[table],"by":[0.0, 3.0, 0.0],"count":2}));
    // SketchCraft's own components keep no groups, but an imported .skp's do: put the top's faces in a group inside
    // the Table, as an import leaves it
    {
        let did = e.model.instances[&(table as u32)].def;
        let d = e.model.definitions.get_mut(&did).unwrap();
        let inner = std::sync::Arc::make_mut(&mut d.model);
        let gid = 900_000;
        inner.groups.insert(gid, sketchcraft::model::Group { name: "Top".into(), ..Default::default() });
        for f in inner.faces.values_mut() {
            f.group = Some(gid);
        }
    }

    let dir = std::env::temp_dir().join(format!("sc-blend-nested-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tables.glb");
    sketchcraft::export::write_glb_tree(&e.model, &path.to_string_lossy()).unwrap();
    let doc = glb_json(&path);
    let nodes = doc["nodes"].as_array().unwrap();
    let tables: Vec<&Value> = nodes.iter().filter(|n| n["name"] == "Table").collect();
    assert_eq!(tables.len(), 3, "{nodes:?}");
    for t in &tables {
        let kids: Vec<&str> = t["children"].as_array().unwrap().iter().map(|k| nodes[k.as_u64().unwrap() as usize]["name"].as_str().unwrap()).collect();
        assert_eq!(kids.iter().filter(|k| **k == "Leg").count(), 4, "{kids:?}");
        assert_eq!(kids.iter().filter(|k| **k == "Top").count(), 1, "{kids:?}");
    }
    let legs: Vec<&Value> = nodes.iter().filter(|n| n["name"] == "Leg").collect();
    assert_eq!(legs.len(), 12);
    let leg_meshes: std::collections::BTreeSet<u64> = legs.iter().map(|n| n["mesh"].as_u64().unwrap()).collect();
    assert_eq!(leg_meshes.len(), 1, "every leg shares one mesh");
    let top_meshes: std::collections::BTreeSet<u64> = nodes.iter().filter(|n| n["name"] == "Top").map(|n| n["mesh"].as_u64().unwrap()).collect();
    assert_eq!(top_meshes.len(), 1, "every table's top shares one mesh");
    assert_eq!(doc["meshes"].as_array().unwrap().len(), 2, "a leg and a top, nothing else");
    std::fs::remove_dir_all(&dir).ok();
}
