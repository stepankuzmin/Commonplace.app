use super::*;
use std::collections::BTreeMap;

/// The fixtures leave fields out. This fills them in.
fn complete(canvas: &Value) -> Value {
    let documents = canvas["nodes"].as_array().cloned().unwrap_or_default();
    let documents: Vec<Value> = documents
        .into_iter()
        .map(|document| {
            let mut full = json!({ "id": "", "parent_id": null, "title": "", "markdown": "", "base_url": null, "base_url_source": null, "origin": null, "position": {"x": 0, "y": 0},
                "size": null, "font_scale": 1, "collapsed": false, "status": "answered", "read": false, "created_at": null, "extensions": {} });
            for (name, value) in document.as_object().unwrap() {
                full[name] = value.clone();
            }
            // Some fixtures name a source that saved documents may not have.
            if full["base_url_source"] == "document" {
                full["base_url_source"] = "explicit".into();
            }
            let (w,h) = if full["id"] == canvas["root_id"] { ROOT_SIZE } else { CHILD_SIZE };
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
    let edges: Vec<_> = documents
        .iter()
        .filter_map(|document| {
            let parent = document["commonplace"]["parent_id"].as_str()?;
            documents.iter().any(|other| other["id"] == parent).then(|| json!({"id":format!("edge-{}",document["id"].as_str().unwrap()), "fromNode":parent, "toNode":document["id"]}))
        })
        .collect();
    json!({"commonplace":{"id":canvas["book_id"].as_str().filter(|id| !id.is_empty()).unwrap_or("h"), "title":canvas["title"].as_str().unwrap_or("Untitled"),
        "root":canvas["root_id"].as_str().unwrap_or("root"),"created_at":canvas["created_at"],"view_state":canvas["view_state"]},"nodes":documents,"edges":edges})
}

fn pair(value: &Value, names: (&str, &str)) -> Option<(f64, f64)> {
    let part = |name: &str| value[name].as_f64().or_else(|| value[name].as_str()?.parse().ok());
    value.is_object().then(|| (part(names.0).unwrap_or(0.), part(names.1).unwrap_or(0.)))
}

/// Applies an event of a fixture through the methods this app uses.
fn apply(canvas: &mut Canvas, event: &Value, now: &str) -> Result<()> {
    let text = |name: &str| event[name].as_str().map(str::to_string);
    let id = text("node_id").unwrap_or_default();
    let update = |event: &Value| Update {
        title: event["title"].as_str().map(str::to_string),
        markdown: event["markdown"].as_str().map(str::to_string),
        position: pair(&event["position"], ("x", "y")),
        size: pair(&event["size"], ("w", "h")),
        collapsed: event["collapsed"].as_bool(),
        font_scale: event["font_scale"].as_f64(),
    };
    match event["type"].as_str().unwrap_or_default() {
        "branch_request" => {
            let selected_text = text("selected_text").unwrap_or_default();
            return canvas.ask(
                Ask {
                    document_id: id,
                    parent_id: text("parent_id"),
                    is_followup: text("branch_type").map_or(selected_text.trim().is_empty(), |kind| kind == "followup"),
                    selected_text,
                    question: text("question").unwrap_or_default(),
                    quick_question: text("lens"),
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
            canvas.progress(&id, &text("markdown").unwrap_or_default(), run);
        }
        "node_answered" => {
            if canvas.document(&id).is_none() {
                // The app always asks before it answers. The fixtures also have an answer that nobody asked for.
                let document = json!({ "book_id": "x", "root_id": id, "nodes": [{ "id": id, "parent_id": event["parent_id"], "origin": event["origin"], "created_at": event["created_at"], "status": "pending" }] });
                let mut answer = Arc::unwrap_or_clone(state::read(complete(&document))?.documents[&id].clone());
                answer.parent_id = text("parent_id");
                canvas.insert(answer);
            }
            canvas.answer(&id, event["title"].as_str(), event["markdown"].as_str(), None);
            canvas.update(&id, Update { title: None, markdown: None, ..update(event) });
            if let (Some(document), Some(address)) = (canvas.document_mut(&id), text("base_url")) {
                (document.base_url, document.base_url_source) = (Some(address), text("base_url_source"));
                json_canvas::normalize_base(document);
            }
        }
        "delete_node" => {
            let listed: Vec<String> = event["node_ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            return canvas.take(&if listed.is_empty() { canvas.branch(&id) } else { listed }).map(drop);
        }
        "node_update" => canvas.update(&id, update(event)),
        "nodes_update" => {
            for event in event["nodes"].as_array().into_iter().flatten() {
                let id = event["node_id"].as_str().unwrap_or_default();
                canvas.update(id, Update { title: None, markdown: None, ..update(event) });
                // The fixtures forget a size without a width or a height. This app never sets one.
                if let Some(document) = canvas.document_mut(id).filter(|document| document.size.is_some_and(|(w, h)| w == 0. || h == 0.)) {
                    document.size = None;
                }
            }
        }
        "view_state" => canvas.set_view_state(&event["state"]),
        "book_title" => canvas.title = text("title").unwrap_or_default(),
        "node_origin" => canvas.set_origin(&id, event["origin"].clone()),
        "node_extensions_patch" => canvas.set_extension(&id, event["namespace"].as_str().unwrap_or_default(), event["value"].clone()),
        "block_state" => event["state"].as_object().into_iter().for_each(|state| canvas.set_block_state(&id, event["block_id"].as_str().unwrap_or_default(), state)),
        other => bail!("Unsupported canvas event: {other}"),
    }
    Ok(())
}

#[test]
fn every_change_does_what_the_fixtures_expect() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("../../tests/fixtures/reducer-cases.json")).unwrap();
    let mut wrong = vec![];
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        // A canvas always has documents, so the case without any gets its first one here.
        let mut canvas = state::read(complete(&case["initial"])).unwrap_or_else(|error| panic!("{name}: {error}"));
        let result = case["events"].as_array().unwrap().iter().try_for_each(|step| apply(&mut canvas, &step["event"], step["options"]["now"].as_str().unwrap_or("now")));
        if let Some(expected) = case["expected_error"].as_str() {
            let error = result.err().map(|error| error.to_string());
            if error.as_deref() != Some(expected) {
                wrong.push(format!("{name}\n  ours     {error:?}\n  expected {expected:?}"));
            }
            continue;
        }
        result.unwrap_or_else(|error| panic!("{name}: {error}"));
        // The reducer fixtures describe all cards, including pending ones, and the person's view.
        let result = |canvas: &Canvas| json!([json_canvas::write(canvas, &Value::Null), canvas.state.view_state]);
        let ours = result(&canvas);
        let expected = result(&state::read(complete(&case["expected"])).unwrap_or_else(|error| panic!("{name}: {error}")));
        if ours != expected {
            wrong.push(format!("{name}\n  ours     {ours}\n  expected {expected}"));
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
        let (canvas, files) = portable::import(&text).unwrap_or_else(|error| panic!("{name}: {error}"));
        let exported = portable::export(&canvas, &files).unwrap();
        let mut expected: Value = serde_json::from_str(&text).unwrap();
        expected["commonplace"].as_object_mut().unwrap().shift_remove("view_state");
        let nodes = expected["nodes"].as_array_mut().unwrap();
        nodes.retain(|node| node["commonplace"]["status"] == "answered");
        for node in nodes.iter_mut() {
            let meta = node["commonplace"].as_object_mut().unwrap();
            meta.shift_remove("read");
            meta.shift_remove("status");
        }
        let ids: HashSet<_> = nodes.iter().map(|node| node["id"].as_str().unwrap().to_string()).collect();
        expected["edges"].as_array_mut().unwrap().retain(|edge| ids.contains(edge["toNode"].as_str().unwrap()));
        assert_eq!(serde_json::from_str::<Value>(&exported).unwrap(), expected, "{name}");
        // A second export must keep field order stable.
        assert_eq!(portable::export(&portable::import(&exported).unwrap().0, &files).unwrap(), exported, "{name}");
    }
}

#[test]
fn a_snapshot_can_be_imported_again() {
    for (name, text) in corpus() {
        let (canvas, files) = portable::import(&text).unwrap();
        let page = portable::snapshot(&canvas, &files);
        let (again, again_files) = portable::import(&page).unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut finished = canvas;
        finished.documents.retain(|_, document| !document.is_pending);
        finished.state = Default::default();
        assert_eq!(again, finished, "{name}");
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
fn a_snapshot_leaves_out_what_the_person_did() {
    let mut canvas = Canvas::new("a <b>", "text </script> & more", None);
    let root = canvas.root_id.clone();
    canvas.set_extension(&root, "future", json!({ "x": 1 }));
    canvas.set_extension(&root, "canvas", json!({ "pin": { "x": 1, "y": 2, "scale": 1 } }));
    let page = portable::snapshot(&canvas, &Default::default());
    assert!(page.contains("<title>a &lt;b&gt;</title>") && !page.contains("text </script>"));
    let extensions = portable::import(&page).unwrap().0.documents[&root].extensions.clone();
    assert_eq!(Value::from(extensions), json!({ "canvas": { "pin": { "x": 1, "y": 2, "scale": 1 } } }));
}

#[test]
fn a_snapshot_leaves_out_what_nobody_sees() {
    let mut canvas = Canvas::new("Title", "New text", None);
    let root = canvas.root_id.clone();
    let ask = Ask { document_id: "ask".into(), parent_id: Some(root.clone()), quick_question: Some("eli5".into()), instruction: Some("I am dyslexic.".into()), ..Default::default() };
    canvas.ask(ask, "1").unwrap();
    canvas.answer("ask", None, Some("An answer."), None);
    let reaction = New { id: "up".into(), parent_id: Some(root.clone()), markdown: "👍".into(), instruction: Some("I am in a hurry.".into()), is_note: true, is_docked: true, ..Default::default() };
    canvas.create(reaction, "2").unwrap();
    canvas.set_extension("up", "note", json!({ "docked": true, "reaction": true }));
    canvas.set_extension(&root, "pdf", json!({ "version": 2 }));
    canvas.begin_transcription(&root, false);
    canvas.progress(&root, "The new text.", None);
    canvas.end_transcription(&root, true);
    let page = portable::snapshot(&canvas, &Default::default());
    assert!(!page.contains("I am dyslexic.") && !page.contains("I am in a hurry.") && !page.contains("New text"));
    let read = portable::import(&page).unwrap().0;
    assert_eq!((read.documents["ask"].markdown.as_str(), &read.documents["ask"].origin["lens"]), ("An answer.", &json!("eli5")));
    assert!(read.documents["up"].is_reaction() && read.documents["up"].markdown == "👍");
    // A file of the person keeps the instructions.
    let saved = portable::export(&canvas, &Default::default()).unwrap();
    assert!(["I am dyslexic.", "I am in a hurry."].iter().all(|text| saved.contains(text)));
    // A PDF whose text is not finished has its own text.
    canvas.begin_transcription(&root, false);
    canvas.progress(&root, "Half of", None);
    let read = portable::import(&portable::snapshot(&canvas, &Default::default())).unwrap().0;
    assert!(!read.documents[&root].is_transcribing());
    assert_eq!(read.documents[&root].markdown, "The new text.");
}

#[test]
fn files_of_removed_cards_are_removed_unless_another_card_shows_them() {
    let mut canvas = Canvas::new("t", "![](asset:a.png)", None);
    let root = canvas.root_id.clone();
    let note = |id: &str, markdown: &str| New { id: id.into(), parent_id: Some(root.clone()), markdown: markdown.into(), is_note: true, ..Default::default() };
    canvas.create(note("n", "![](asset:a.png) ![](asset:b.png) xasset:c.png"), "now").unwrap();
    canvas.create(note("m", "after it"), "now").unwrap();
    let before = canvas.clone();
    let removed = canvas.take(&canvas.branch("n")).unwrap();
    assert_eq!(canvas.orphaned_assets(&removed), ["b.png"]);
    canvas.put_back(removed);
    assert_eq!(canvas.documents.keys().collect::<Vec<_>>(), before.documents.keys().collect::<Vec<_>>());
    assert_eq!(canvas, before);
}

#[test]
fn a_note_that_becomes_a_question_keeps_the_size_that_was_chosen() {
    let mut canvas = Canvas::new("t", "one two", None);
    for id in ["chosen", "usual"] {
        canvas.create(New { id: id.into(), markdown: "Why?".into(), is_note: true, size: Some((300., 180.)), ..Default::default() }, "now").unwrap();
    }
    canvas.resize("chosen", (500., 700.));
    for id in ["chosen", "usual"] {
        canvas.turn_into_question(id, "Why?", None, "now");
    }
    let size = |id: &str| (canvas.documents[id].size, canvas.documents[id].has_fixed_height());
    assert_eq!((size("chosen"), size("usual")), ((Some((500., 700.)), true), (Some((300., 180.)), false)));
}

#[test]
fn a_note_becomes_the_question_it_asks() {
    let mut canvas = Canvas::new("t", "one two", None);
    let root = canvas.root_id.clone();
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
    canvas.create(note("n", &root, &anchor), "now").unwrap();
    canvas.create(note("whole", &root, &Value::Null), "now").unwrap();
    canvas.create(note("below", "whole", &Value::Null), "now").unwrap();
    assert!(canvas.can_become_question("n") && !canvas.can_become_question("whole") && !canvas.can_become_question(&root));
    canvas.turn_into_question("n", "Why? ![](asset:paste-1.png)", Some((5., 6.)), "now");
    let document = canvas.document("n").unwrap();
    assert!(document.is_pending && !document.is_note() && !document.is_followup() && document.markdown.is_empty());
    assert_eq!((document.position, &document.origin["selected_text"], &document.origin["anchor"]), ((5., 6.), &"two".into(), &anchor));
    assert_eq!(document.origin["attachment_assets"], json!(["paste-1.png"]));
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
    let (mut canvas, files) = portable::import(&file.to_string()).unwrap();
    assert_eq!(canvas.trail("b").iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(canvas.documents["b"].markdown, "Folder/A.md#Intro");
    let mut exported: Value = serde_json::from_str(&portable::export(&canvas, &files).unwrap()).unwrap();
    exported.as_object_mut().unwrap().shift_remove("commonplace");
    for document in exported["nodes"].as_array_mut().unwrap() {
        document.as_object_mut().unwrap().shift_remove("commonplace");
    }
    assert_eq!(exported, file);
    canvas.create(New { id: "new".into(), parent_id: Some("a".into()), markdown: "More".into(), position: (2.6, -1.7), ..Default::default() }, "now").unwrap();
    let saved = state::write(&canvas, &Value::Null);
    assert_eq!(saved["nodes"][4]["x"], 3);
    assert_eq!(saved["nodes"][4]["y"], -2);
    assert_eq!(saved["edges"][3], json!({"id":"edge-new_","fromNode":"a","toNode":"new"}));
    let removed = canvas.take(&["b".into()]).unwrap();
    assert_eq!(state::write(&canvas, &Value::Null)["edges"].as_array().unwrap().len(), 1);
    canvas.put_back(removed);
    assert_eq!(state::write(&canvas, &Value::Null), saved);
}

#[test]
fn a_canvas_starts_with_a_card_and_not_with_the_group_behind_it() {
    let document = |id: &str, kind: &str, text: &str| json!({"id":id,"type":kind,"label":text,"text":text,"x":0,"y":0,"width":200,"height":80});
    let (group, card) = (document("g", "group", "Ideas"), document("a", "text", "Main topic"));
    let start = |documents: Value, edges: Value| {
        let canvas = state::read(json!({"nodes":documents,"edges":edges})).unwrap();
        (canvas.root_id, canvas.title)
    };
    assert_eq!(start(json!([group, card]), json!([])), ("a".into(), "Main topic".into()));
    assert_eq!(start(json!([group]), json!([])), ("g".into(), "Ideas".into()));
    assert_eq!(start(json!([group, card]), json!([{"id":"e","fromNode":"g","toNode":"a"}])), ("g".into(), "Ideas".into()));
}

#[test]
fn a_question_with_a_picture_can_start_a_canvas() {
    let mut canvas = state::read(json!({})).unwrap();
    let ask = |id: &str, parent: Option<&str>| Ask { document_id: id.into(), parent_id: parent.map(str::to_string), question: "What is this?".into(), attachments: vec!["paste-1.png".into()], ..Default::default() };
    assert!(canvas.ask(ask("lost", Some("missing")), "now").is_err());
    canvas.ask(ask("q", None), "now").unwrap();
    // The request for a first document has no place for pictures, so this stays an ordinary question.
    assert_eq!((canvas.root_id.as_str(), &canvas.documents["q"].origin["web_root_question"]), ("q", &Value::Null));
}

#[test]
fn notes_on_a_card_lie_beside_all_cards_in_the_file() {
    let mut canvas = Canvas::new("Root", "text", None);
    let root = canvas.root_id.clone();
    let new = |id: &str, parent: &str, is_docked, position| New { id: id.into(), parent_id: Some(parent.into()), markdown: "words".into(), is_note: true, is_docked, position, ..Default::default() };
    canvas.create(new("card", &root, false, (550., 700.)), "now").unwrap();
    for (id, parent) in [("one", root.as_str()), ("two", &root), ("three", "card")] {
        canvas.create(new(id, parent, true, (0., 0.)), "now").unwrap();
    }
    let saved = state::write(&canvas, &Value::Null);
    let places: Vec<_> = saved["nodes"].as_array().unwrap().iter().map(|document| (document["x"].as_i64().unwrap(), document["y"].as_i64().unwrap())).collect();
    assert_eq!(places, [(0, 0), (550, 700), (1040, 0), (1040, 490), (1040, 980)]);
    assert_eq!(state::write(&state::read(saved.clone()).unwrap(), &Value::Null), saved);
}

#[test]
fn cards_from_other_apps_are_named_after_their_first_line() {
    let document = |id: &str, text: &str| json!({"id":id,"type":"text","text":text,"x":0,"y":0,"width":200,"height":80});
    let canvas = state::read(json!({"nodes":[document("a", "\n## Main topic\nMore"), document("b", "Detail"), document("c", "")]})).unwrap();
    assert_eq!(canvas.title, "Main topic");
    assert_eq!(canvas.documents.values().map(|document| document.title.as_str()).collect::<Vec<_>>(), ["Main topic", "Detail", ""]);
}

#[test]
fn arrays_are_optional_and_broken_graphs_are_refused() {
    for text in ["{}", r#"{"nodes":[]}"#, r#"{"edges":[]}"#] {
        assert!(portable::import(text).unwrap().0.documents.is_empty());
    }
    let document = json!({"id":"a","type":"text","text":"ok","x":1,"y":2,"width":3,"height":4});
    for file in [
        json!({"schema_version":2,"nodes":[]}),
        json!({"nodes":null}),
        json!({"nodes":[document,document]}),
        json!({"edges":[{"id":"e","fromNode":"a","toNode":"a"}]}),
        json!({"commonplace":true}),
        json!({"nodes":[{"id":"a","type":"text"}]}),
    ] {
        assert!(portable::import(&file.to_string()).is_err(), "{file}");
    }
    for (name, value) in [("x", json!(0.1)), ("width", json!(0)), ("text", Value::Null), ("type", json!("unknown")), ("commonplace", json!(1))] {
        let mut bad = document.clone();
        bad[name] = value;
        assert!(state::read(json!({"nodes":[bad]})).is_err());
    }
}

#[test]
fn a_size_that_was_chosen_is_in_the_file_and_no_other_card_has_one() {
    let mut canvas = Canvas::new("Root", "Text", None);
    let root = canvas.root_id.clone();
    for id in ["chosen", "usual"] {
        canvas.create(New { id: id.into(), parent_id: Some(root.clone()), markdown: "Text".into(), size: Some((420., 460.)), ..Default::default() }, "now").unwrap();
    }
    canvas.set_extension("chosen", "canvas", json!({ "collapse_stack": 1 }));
    let before = canvas.revision();
    canvas.resize("chosen", (420., 460.));
    assert_ne!(canvas.revision(), before, "agents learn of it");
    let read = state::read(state::write(&canvas, &Value::Null)).unwrap();
    let document = &read.documents["chosen"];
    assert_eq!((document.size, document.has_fixed_height(), &document.extension("canvas")["collapse_stack"]), (Some((420., 460.)), true, &json!(1)));
    assert!(read.documents.values().all(|document| document.id == "chosen" || !document.has_fixed_height()));
}

#[test]
fn another_editor_can_resize_an_automatically_sized_card() {
    let canvas = Canvas::new("Root", "Text", None);
    let mut file = state::write(&canvas, &Value::Null);
    file["nodes"][0]["width"] = 700.into();
    let changed = state::read(file).unwrap();
    assert_eq!(changed.documents[0].size, Some((700., 580.)));
    assert_eq!(state::write(&changed, &Value::Null)["nodes"][0]["width"], 700);
}

#[test]
fn a_person_changes_answers_and_documents_but_no_pdf_link_or_note() {
    let file = json!({ "nodes": [
        { "id": "text", "type": "text", "x": 0, "y": 0, "width": 300, "height": 200, "text": "Old words" },
        { "id": "link", "type": "link", "x": 0, "y": 300, "width": 300, "height": 200, "url": "https://example.com" },
        { "id": "file", "type": "file", "x": 0, "y": 600, "width": 300, "height": 200, "file": "a.md" },
        { "id": "group", "type": "group", "x": 0, "y": 900, "width": 300, "height": 200, "label": "Group" },
    ] });
    let mut canvas = state::read(file).unwrap();
    canvas.ask(Ask { document_id: "why".into(), parent_id: Some("text".into()), question: "Why?".into(), ..Default::default() }, "1").unwrap();
    assert!(!canvas.can_edit_text("why"), "it has no answer yet");
    canvas.answer("why", None, Some("Because."), None);
    canvas.create(New { id: "note".into(), markdown: "A note".into(), is_note: true, ..Default::default() }, "1").unwrap();
    canvas.create(New { id: "pdf".into(), markdown: "Its text".into(), ..Default::default() }, "1").unwrap();
    canvas.set_extension("pdf", "pdf", json!({ "source": {} }));
    let can: Vec<&str> = canvas.documents.keys().map(String::as_str).filter(|id| canvas.can_edit_text(id)).collect();
    assert_eq!(can, ["text", "why"]);

    assert!(!canvas.edit_text("text", " Old words ", "2") && !canvas.edit_text("text", "  ", "2"), "nothing has changed");
    assert!(canvas.edit_text("text", "New words", "2") && canvas.edit_text("why", "Because of that.", "2"));
    assert_eq!((canvas.documents["text"].markdown.as_str(), canvas.documents["why"].markdown.as_str()), ("New words", "Because of that."));
    assert_eq!((canvas.documents["text"].history.count(), canvas.documents["why"].history.count()), (1, 2), "only an answer has versions");
}
