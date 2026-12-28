use super::*;
use std::collections::BTreeMap;

/// The fixtures of the original leave fields out. This fills them in, as the original does when it reads a document.
fn complete(hole: &Value) -> Value {
    let nodes = hole["nodes"].as_array().cloned().unwrap_or_default();
    let nodes: Vec<Value> = nodes
        .into_iter()
        .map(|node| {
            let mut full = json!({ "id": "", "parent_id": null, "title": "", "markdown": "", "base_url": null, "base_url_source": null, "origin": null, "position": {"x": 0, "y": 0},
                "size": null, "font_scale": 1, "collapsed": false, "status": "answered", "read": false, "created_at": null, "extensions": {} });
            for (name, value) in node.as_object().unwrap() {
                full[name] = value.clone();
            }
            // Some fixtures name a source that saved documents may not have.
            if full["base_url_source"] == "document" {
                full["base_url_source"] = "explicit".into();
            }
            let (w,h) = if full["id"] == hole["root_id"] { ROOT_SIZE } else { CHILD_SIZE };
            let size = full["size"].clone();
            let position = full["position"].clone();
            full["autoSize"] = size.is_null().into();
            let mut raw = json!({"id": full["id"], "type":"text", "text":full["markdown"], "commonplace":full});
            for (name, value, fallback) in [("x", &position["x"], 0), ("y", &position["y"], 0), ("width", &size["w"], w as i64), ("height", &size["h"], h as i64)] {
                raw[name] = value.as_f64().map_or(fallback, |v| v.round() as i64).into();
            }
            raw
        })
        .collect();
    let edges: Vec<_> = nodes
        .iter()
        .filter_map(|node| {
            let parent = node["commonplace"]["parent_id"].as_str()?;
            nodes.iter().any(|other| other["id"] == parent).then(|| json!({"id":format!("edge-{}",node["id"].as_str().unwrap()), "fromNode":parent, "toNode":node["id"]}))
        })
        .collect();
    json!({"commonplace":{"id":hole["hole_id"].as_str().filter(|id| !id.is_empty()).unwrap_or("h"), "title":hole["title"].as_str().unwrap_or("Untitled"),
        "root":hole["root_id"].as_str().unwrap_or("root"),"created_at":hole["created_at"],"view_state":hole["view_state"]},"nodes":nodes,"edges":edges})
}

fn pair(value: &Value, names: (&str, &str)) -> Option<(f64, f64)> {
    let part = |name: &str| value[name].as_f64().or_else(|| value[name].as_str()?.parse().ok());
    value.is_object().then(|| (part(names.0).unwrap_or(0.), part(names.1).unwrap_or(0.)))
}

/// Applies an event of the original through the methods this app uses.
fn apply(hole: &mut Hole, event: &Value, now: &str) -> Result<()> {
    let text = |name: &str| event[name].as_str().map(str::to_string);
    let id = text("node_id").unwrap_or_default();
    let update = |event: &Value| Update {
        title: event["title"].as_str().map(str::to_string),
        markdown: event["markdown"].as_str().map(str::to_string),
        position: pair(&event["position"], ("x", "y")),
        size: pair(&event["size"], ("w", "h")),
        collapsed: event["collapsed"].as_bool(),
        font_scale: event["font_scale"].as_f64(),
        read: event["read"].as_bool(),
    };
    match event["type"].as_str().unwrap_or_default() {
        "branch_request" => {
            let selected_text = text("selected_text").unwrap_or_default();
            return hole.ask(
                Ask {
                    node_id: id,
                    parent_id: text("parent_id"),
                    is_followup: text("branch_type").map_or(selected_text.trim().is_empty(), |kind| kind == "followup"),
                    selected_text,
                    question: text("question").unwrap_or_default(),
                    lens: text("lens"),
                    instruction: text("instruction"),
                    anchor: event["anchor"].clone(),
                    attachments: vec![],
                    crop: None,
                    position: pair(&event["position"], ("x", "y")).unwrap_or_default(),
                    size: pair(&event["size"], ("w", "h")),
                },
                now,
            );
        }
        "node_progress" => {
            let run = event["run"]["id"].as_str().zip(event["run"]["seq"].as_u64()).map(|(id, step)| Run { id: id.into(), step });
            hole.progress(&id, &text("markdown").unwrap_or_default(), run);
        }
        "node_answered" => {
            if hole.node(&id).is_none() {
                // The app always asks before it answers. The original also takes an answer that nobody asked for.
                let node = json!({ "hole_id": "x", "root_id": id, "nodes": [{ "id": id, "parent_id": event["parent_id"], "origin": event["origin"], "created_at": event["created_at"], "status": "pending" }] });
                let mut answer = Arc::unwrap_or_clone(format::read(complete(&node))?.nodes[&id].clone());
                answer.parent_id = text("parent_id");
                hole.insert(answer);
            }
            hole.answer(&id, event["title"].as_str(), event["markdown"].as_str(), None);
            hole.update(&id, Update { title: None, markdown: None, ..update(event) });
            if let (Some(node), Some(address)) = (hole.node_mut(&id), text("base_url")) {
                (node.base_url, node.base_url_source) = (Some(address), text("base_url_source"));
                format::normalize_base(node);
            }
        }
        "delete_node" => {
            let listed: Vec<String> = event["node_ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            return hole.take(&if listed.is_empty() { hole.subtree(&id) } else { listed }).map(drop);
        }
        "node_update" => hole.update(&id, update(event)),
        "nodes_update" => {
            for event in event["nodes"].as_array().into_iter().flatten() {
                let id = event["node_id"].as_str().unwrap_or_default();
                hole.update(id, Update { title: None, markdown: None, ..update(event) });
                // The original forgets a size without a width or a height. This app never sets one.
                if let Some(node) = hole.node_mut(id).filter(|node| node.size.is_some_and(|(w, h)| w == 0. || h == 0.)) {
                    node.size = None;
                }
            }
        }
        "view_state" => hole.set_view_state(&event["state"]),
        "hole_title" => hole.title = text("title").unwrap_or_default(),
        "node_origin" => hole.set_origin(&id, event["origin"].clone()),
        "node_extensions_patch" => hole.set_extension(&id, event["namespace"].as_str().unwrap_or_default(), event["value"].clone()),
        "block_state" => event["state"].as_object().into_iter().for_each(|state| hole.set_block_state(&id, event["block_id"].as_str().unwrap_or_default(), state)),
        other => bail!("Unsupported hole event: {other}"),
    }
    Ok(())
}

#[test]
fn every_change_does_what_it_does_in_the_original() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("../../tests/fixtures/reducer-cases.json")).unwrap();
    let mut wrong = vec![];
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        // A document always has nodes, so the case without any gets its first one here.
        let mut hole = format::read(complete(&case["initial"])).unwrap_or_else(|error| panic!("{name}: {error}"));
        let result = case["events"].as_array().unwrap().iter().try_for_each(|step| apply(&mut hole, &step["event"], step["options"]["now"].as_str().unwrap_or("now")));
        if let Some(expected) = case["expected_error"].as_str() {
            let error = result.err().map(|error| error.to_string());
            if error.as_deref() != Some(expected) {
                wrong.push(format!("{name}\n  ours     {error:?}\n  original {expected:?}"));
            }
            continue;
        }
        result.unwrap_or_else(|error| panic!("{name}: {error}"));
        let ours = format::write(&hole, &Value::Null);
        let expected = format::write(&format::read(complete(&case["expected"])).unwrap_or_else(|error| panic!("{name}: {error}")), &Value::Null);
        if ours != expected {
            wrong.push(format!("{name}\n  ours     {ours}\n  original {expected}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

fn corpus() -> BTreeMap<String, String> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/corpus");
    let files = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    files.map(|path| (path.file_stem().unwrap().to_string_lossy().to_string(), std::fs::read_to_string(path).unwrap())).collect()
}

#[test]
fn a_canvas_comes_out_as_it_went_in() {
    let corpus = corpus();
    assert_eq!(corpus.len(), 19);
    for (name, text) in corpus {
        let (hole, files) = portable::import(&text).unwrap_or_else(|error| panic!("{name}: {error}"));
        let exported = portable::export(&hole, &files);
        assert_eq!(serde_json::from_str::<Value>(&exported).unwrap(), serde_json::from_str::<Value>(&text).unwrap(), "{name}");
        // A second export must keep field order stable.
        assert_eq!(portable::export(&portable::import(&exported).unwrap().0, &files), exported, "{name}");
    }
}

#[test]
fn a_snapshot_can_be_imported_again() {
    for (name, text) in corpus() {
        let (hole, files) = portable::import(&text).unwrap();
        let page = portable::snapshot(&hole, &files);
        let (again, again_files) = portable::import(&page).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(again, hole, "{name}");
        assert!(again_files.iter().all(|(file, bytes)| files[file] == *bytes), "{name}");
    }
}

#[test]
fn newer_and_broken_files_are_refused() {
    let text = &corpus()["01-empty-root"];
    let change = |edit: &dyn Fn(&mut Value)| {
        let mut file: Value = serde_json::from_str(text).unwrap();
        edit(&mut file);
        portable::import(&file.to_string()).unwrap_err().to_string()
    };
    assert_eq!(change(&|file| file["schema_version"] = 3.into()), "Expected JSON Canvas");
    assert_eq!(change(&|file| file["format_version"] = 2.into()), "Expected JSON Canvas");
    assert_eq!(change(&|file| file["nodes"][0]["commonplace"]["status"] = "done".into()), "Persisted node root status is invalid");
    assert_eq!(
        change(&|file| file["commonplace"]["assets"] = json!({ "../x.png": "" })).split(';').next().unwrap(),
        "asset name must be a lowercase filename with one extension from png, jpg, jpeg, gif, webp, svg, pdf"
    );
    assert_eq!(change(&|file| file["commonplace"]["assets"] = json!({ "x.png": "%" })), "Import failed: asset data is not valid base64.");
}

#[test]
fn a_shared_file_never_carries_the_key_of_a_provider() {
    let mut file: Value = serde_json::from_str(&corpus()["01-empty-root"]).unwrap();
    file["nodes"][0]["commonplace"]["extensions"] = json!({ "future": { "rh-web-api-keys": "secret", "kept": 1 } });
    let (hole, files) = portable::import(&file.to_string()).unwrap();
    assert!(!portable::export(&hole, &files).contains("secret"));
    assert_eq!(hole.nodes["root"].extension("future"), &json!({ "kept": 1 }));
}

#[test]
fn a_snapshot_leaves_out_what_the_person_did() {
    let mut hole = Hole::new("a <b>", "text </script> & more", None);
    let root = hole.root_id.clone();
    hole.set_extension(&root, "future", json!({ "x": 1 }));
    hole.set_extension(&root, "canvas", json!({ "pin": { "x": 1, "y": 2, "scale": 1 } }));
    let page = portable::snapshot(&hole, &Default::default());
    assert!(page.contains("<title>a &lt;b&gt;</title>") && !page.contains("text </script>"));
    let extensions = portable::import(&page).unwrap().0.nodes[&root].extensions.clone();
    assert_eq!(Value::from(extensions), json!({ "canvas": { "pin": { "x": 1, "y": 2, "scale": 1 } } }));
}

#[test]
fn files_of_removed_cards_are_removed_unless_another_card_shows_them() {
    let mut hole = Hole::new("t", "![](asset:a.png)", None);
    let root = hole.root_id.clone();
    let note = |id: &str, markdown: &str| New { id: id.into(), parent_id: Some(root.clone()), markdown: markdown.into(), is_note: true, ..Default::default() };
    hole.create(note("n", "![](asset:a.png) ![](asset:b.png) xasset:c.png"), "now").unwrap();
    hole.create(note("m", "after it"), "now").unwrap();
    let before = hole.clone();
    let removed = hole.take(&hole.subtree("n")).unwrap();
    assert_eq!(hole.orphaned_assets(&removed), ["b.png"]);
    hole.put_back(removed);
    assert_eq!(hole.nodes.keys().collect::<Vec<_>>(), before.nodes.keys().collect::<Vec<_>>());
    assert_eq!(hole, before);
}

#[test]
fn a_note_becomes_the_question_it_asks() {
    let mut hole = Hole::new("t", "one two", None);
    let root = hole.root_id.clone();
    let anchor = json!({ "offset_start": 4, "offset_end": 7 });
    let note = |id: &str, parent: &str, anchor: &Value| New {
        id: id.into(),
        parent_id: Some(parent.into()),
        markdown: "Why?".into(),
        is_note: true,
        is_docked: true,
        anchor: anchor.clone(),
        selected_text: "two".into(),
        ..Default::default()
    };
    hole.create(note("n", &root, &anchor), "now").unwrap();
    hole.create(note("whole", &root, &Value::Null), "now").unwrap();
    hole.create(note("below", "whole", &Value::Null), "now").unwrap();
    assert!(hole.can_become_question("n") && !hole.can_become_question("whole") && !hole.can_become_question(&root));
    hole.turn_into_question("n", "Why? ![](asset:paste-1.png)", Some((5., 6.)), "now");
    let node = hole.node("n").unwrap();
    assert!(node.is_pending && !node.is_note() && !node.is_followup() && node.markdown.is_empty());
    assert_eq!((node.position, &node.origin["selected_text"], &node.origin["anchor"]), ((5., 6.), &"two".into(), &anchor));
    assert_eq!(node.origin["attachment_assets"], json!(["paste-1.png"]));
}

#[test]
fn plain_canvas_keeps_order_types_and_all_connections() {
    let file = json!({
        "extra": 1,
        "nodes": [
            {"id":"g","type":"group","x":-10,"y":0,"width":600,"height":600,"background":"bg.jpg","backgroundStyle":"ratio","label":"Group"},
            {"id":"a","type":"text","x":0,"y":20,"width":200,"height":80,"text":"# First","color":"2","plugin":true},
            {"id":"b","type":"file","x":10,"y":30,"width":100,"height":90,"file":"Folder/A.md","subpath":"#Intro"},
            {"id":"c","type":"link","x":40,"y":50,"width":100,"height":60,"url":"https://example.org/"}
        ],
        "edges": [
            {"id":"edge-new","fromNode":"a","toNode":"b","fromSide":"right","toSide":"left","fromEnd":"arrow","toEnd":"none","color":"#ff0000","label":"see"},
            {"id":"cycle","fromNode":"b","toNode":"a"},
            {"id":"second","fromNode":"c","toNode":"b"}
        ]
    });
    let (mut hole, files) = portable::import(&file.to_string()).unwrap();
    assert_eq!(hole.lineage("b").iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(hole.nodes["b"].markdown, "Folder/A.md#Intro");
    let mut exported: Value = serde_json::from_str(&portable::export(&hole, &files)).unwrap();
    exported.as_object_mut().unwrap().shift_remove("commonplace");
    for node in exported["nodes"].as_array_mut().unwrap() {
        node.as_object_mut().unwrap().shift_remove("commonplace");
    }
    assert_eq!(exported, file);
    hole.create(New { id: "new".into(), parent_id: Some("a".into()), markdown: "More".into(), position: (2.6, -1.7), ..Default::default() }, "now").unwrap();
    let saved = format::write(&hole, &Value::Null);
    assert_eq!(saved["nodes"][4]["x"], 3);
    assert_eq!(saved["nodes"][4]["y"], -2);
    assert_eq!(saved["edges"][3], json!({"id":"edge-new_","fromNode":"a","toNode":"new"}));
    let removed = hole.take(&["b".into()]).unwrap();
    assert_eq!(format::write(&hole, &Value::Null)["edges"].as_array().unwrap().len(), 1);
    hole.put_back(removed);
    assert_eq!(format::write(&hole, &Value::Null), saved);
}

#[test]
fn arrays_are_optional_and_broken_graphs_are_refused() {
    for text in ["{}", r#"{"nodes":[]}"#, r#"{"edges":[]}"#] {
        assert!(portable::import(text).unwrap().0.nodes.is_empty());
    }
    let node = json!({"id":"a","type":"text","text":"ok","x":1,"y":2,"width":3,"height":4});
    for file in [
        json!({"format":"rabbithole","hole":{}}),
        json!({"schema_version":2,"nodes":[]}),
        json!({"nodes":null}),
        json!({"nodes":[node,node]}),
        json!({"edges":[{"id":"e","fromNode":"a","toNode":"a"}]}),
        json!({"commonplace":true}),
        json!({"nodes":[{"id":"a","type":"text"}]}),
    ] {
        assert!(portable::import(&file.to_string()).is_err(), "{file}");
    }
    for (name, value) in [("x", json!(0.1)), ("width", json!(0)), ("text", Value::Null), ("type", json!("unknown")), ("commonplace", json!(1))] {
        let mut bad = node.clone();
        bad[name] = value;
        assert!(format::read(json!({"nodes":[bad]})).is_err());
    }
}

#[test]
fn another_editor_can_resize_an_automatically_sized_card() {
    let hole = Hole::new("Root", "Text", None);
    let mut file = format::write(&hole, &Value::Null);
    file["nodes"][0]["width"] = 700.into();
    let changed = format::read(file).unwrap();
    assert_eq!(changed.nodes[0].size, Some((700., 580.)));
    assert_eq!(format::write(&changed, &Value::Null)["nodes"][0]["width"], 700);
}
