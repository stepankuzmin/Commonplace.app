use super::*;
use crate::book::{Ask, New, Run, change, portable, versions::Field};

/// Everything that is not finished in these tests has this in it.
const UNFINISHED: &str = "UNFINISHED";

fn ask(canvas: &mut Canvas, id: &str, parent: &str, words: &str) {
    let anchor = if words.is_empty() { Value::Null } else { json!({ "offset_start": 0, "offset_end": words.len() }) };
    canvas.ask(Ask { document_id: id.into(), parent_id: Some(parent.into()), question: format!("What is {id}?"), selected_text: words.into(), anchor, is_followup: words.is_empty(), ..Default::default() }, "1").unwrap();
}

fn answered(canvas: &mut Canvas, id: &str, parent: &str, words: &str) {
    ask(canvas, id, parent, words);
    canvas.answer(id, Some(id), Some(&format!("{id} is one.")), None);
}

fn note(canvas: &mut Canvas, id: &str, parent: &str, markdown: &str) {
    canvas.create(New { id: id.into(), parent_id: Some(parent.into()), markdown: markdown.into(), is_note: true, ..Default::default() }, "1").unwrap();
}

fn agent(canvas: &mut Canvas, operation: &str, action: Value) -> Value {
    let args = json!({ "canvas": canvas.id, "revision": canvas.revision(), "operation_id": operation, "actions": [action] });
    change::change(canvas, &args, "Codex", "2").unwrap()
}

/// A canvas with something of every kind that a file must not have.
fn busy() -> Canvas {
    let mut canvas = Canvas::new("Plan", "Choose a bid.", None);
    let root = canvas.root_id.clone();
    for id in ["a", "b", "c"] {
        answered(&mut canvas, id, &root, "");
    }
    answered(&mut canvas, "below", "a", "a is");
    // A question without an answer that waits below an older version.
    ask(&mut canvas, "hidden", "b", "");
    canvas.progress("hidden", UNFINISHED, None);
    canvas.set_draft("below", Some(UNFINISHED));
    canvas.ask_again("b", false);
    canvas.begin_ready("2");
    canvas.answer("b", None, Some("b is two."), None);
    // One that waits now, with a note and a connection to it.
    ask(&mut canvas, "waits", &root, "");
    canvas.progress("waits", UNFINISHED, Some(Run { id: "r".into(), step: 1 }));
    note(&mut canvas, "on it", "waits", UNFINISHED);
    canvas.edges_mut().push(json!({ "id": "see", "fromNode": "c", "toNode": "waits", "label": UNFINISHED }));
    canvas.set_draft("a", Some(UNFINISHED));
    canvas.set_unsent(Field::Below("c"), "UNFINISHED ![](asset:unsent.png)");
    canvas.set_unsent(Field::Reader, UNFINISHED);
    // A PDF whose text an agent writes.
    canvas.create(New { id: "pdf".into(), markdown: "Its own text.".into(), ..Default::default() }, "1").unwrap();
    canvas.set_extension("pdf", "pdf", json!({ "version": 2, "converted": false }));
    canvas.begin_transcription("pdf", true);
    canvas.progress("pdf", UNFINISHED, None);
    // What the person did, and what agents did and want to do.
    canvas.set_extension("c", "attention", json!({ "seen_at": 5 }));
    canvas.set_block_state("c", "quiz", json!({ "revealed": true }).as_object().unwrap());
    canvas.set_view_state(&json!({ "mode": "canvas", "node_id": "c", "view": { "x": 4, "y": 5.5, "scale": 1 } }));
    assert_eq!(agent(&mut canvas, "o1", json!({ "op": "add", "text": "From an agent." }))["status"], "saved");
    assert_eq!(agent(&mut canvas, "o2", json!({ "op": "rename_canvas", "title": UNFINISHED }))["status"], "needs_confirmation");
    // The answer to `a` is written again, and `below` goes with it until then.
    canvas.ask_again("a", false);
    assert_eq!(canvas.begin_ready("3"), ["a"]);
    canvas.progress("a", UNFINISHED, None);
    canvas
}

fn names(value: &Value) -> Vec<&str> {
    let mut names: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
    names.sort();
    names
}

/// The rule in CONSTRAINTS.md. A name that is not here is either content, and then it belongs in this list, or it belongs in the state.
#[test]
fn a_file_has_only_finished_content() {
    let canvas = busy();
    let files = ["unsent.png"].map(|name| (name.to_string(), vec![1])).into();
    let file: Value = serde_json::from_str(&portable::export(&canvas, &files).unwrap()).unwrap();
    assert!(!file.to_string().contains(UNFINISHED), "{file:#}");
    assert_eq!(names(&file), ["commonplace", "edges", "nodes"]);
    assert_eq!(names(&file["commonplace"]), ["assets", "created_at", "id", "root", "title", "updated_at"]);
    assert_eq!(file["commonplace"]["assets"], json!({}), "a picture in words that were not sent");
    let nodes = file["nodes"].as_array().unwrap();
    let archive = &nodes.iter().find(|node| node["id"] == canvas.root_id).unwrap()["commonplace"]["extensions"][ARCHIVE];
    assert_eq!(names(archive), ["edges", "nodes"]);
    let ids: Vec<&str> = nodes.iter().map(|node| node["id"].as_str().unwrap()).collect();
    assert_eq!(ids.iter().copied().filter(|id| ["a", "b", "c", "below", "waits", "on it", "pdf", "hidden"].contains(id)).collect::<Vec<_>>(), ["a", "b", "c", "pdf", "below"]);
    for node in nodes.iter().chain(archive["nodes"].as_array().unwrap()) {
        let meta = &node["commonplace"];
        assert_eq!(names(meta), ["autoSize", "base_url", "base_url_source", "collapsed", "created_at", "extensions", "font_scale", "origin", "title"]);
        assert!(names(&meta["extensions"]).iter().all(|name| ["pdf", ARCHIVE, VERSIONS].contains(name)), "{meta}");
        assert!(meta["extensions"]["pdf"].is_null() || names(&meta["extensions"]["pdf"]) == ["converted", "version"]);
        for version in meta["extensions"][VERSIONS]["others"].as_array().into_iter().flatten() {
            assert_eq!((names(version), version["branch"].as_array().unwrap().len()), (vec!["branch", "node"], 0));
        }
    }
}

#[test]
fn a_file_is_complete_without_the_app() {
    let canvas = portable::import(&portable::export(&busy(), &Default::default()).unwrap()).unwrap().0;
    let text = |id: &str| canvas.documents[id].markdown.as_str();
    assert_eq!((text("a"), text("b"), text("pdf")), ("a is one.", "b is two.", "Its own text."));
    assert_eq!((canvas.versions("b").len(), canvas.documents["below"].origin["anchor"]["offset_end"].as_u64()), (2, Some(4)));
    assert!(canvas.documents.values().all(|document| !document.is_pending && !document.is_transcribing()));
    assert_eq!(canvas.state, State::default(), "opening it brings no state");
}

#[test]
fn the_app_has_the_rest_and_puts_it_back() {
    let mut before = busy();
    let mut canvas = read(write(&before, &before.updated_at)).unwrap();
    // The text that was arriving is the only thing that ends with the app.
    before.rest();
    before.begin_transcription("pdf", true);
    assert_eq!(canvas.documents.keys().collect::<Vec<_>>(), before.documents.keys().collect::<Vec<_>>());
    assert!(canvas == before);
    assert_eq!(canvas.edges().count(), read(write(&canvas, &Value::Null)).unwrap().edges().count());
    assert!(canvas.edges().any(|edge| edge["id"] == "see"));
    assert_eq!((canvas.documents["on it"].parent_id.as_deref(), canvas.documents["waits"].markdown.as_str()), (Some("waits"), UNFINISHED));
    assert_eq!((canvas.draft("a"), canvas.draft("below"), canvas.unsent(Field::Reader)), (Some(UNFINISHED), Some(UNFINISHED), UNFINISHED));
    canvas.show_version("b", 0).unwrap();
    assert!(canvas.documents["hidden"].is_pending && canvas.documents["hidden"].parent_id.as_deref() == Some("b"));
    canvas.undo_for_person("o1").unwrap();
    assert!(!canvas.documents.values().any(|document| document.markdown == "From an agent."));
}

#[test]
fn a_change_of_the_state_leaves_the_file_as_it_is() {
    let mut canvas = busy();
    let file = |canvas: &Canvas| Saved::of(canvas, &Value::Null).file.to_string();
    let before = file(&canvas);
    canvas.set_unsent(Field::Below("a"), "More words");
    canvas.set_view_state(&json!({ "mode": "reader", "node_id": "a" }));
    canvas.set_extension("b", "attention", json!({ "seen_at": 9 }));
    canvas.progress("waits", "Even more", None);
    canvas.set_draft("c", Some("Why?"));
    agent(&mut canvas, "o3", json!({ "op": "rename_canvas", "title": "Other" }));
    assert_eq!(file(&canvas), before);
}

#[test]
fn a_first_question_without_an_answer_is_only_in_the_app() {
    let mut canvas = crate::ingest::ask("Why?").unwrap();
    let root = canvas.root_id.clone();
    canvas.create(New { id: "free".into(), markdown: "A note".into(), is_note: true, ..Default::default() }, "1").unwrap();
    let saved = Saved::of(&canvas, &canvas.updated_at);
    assert_eq!(saved.file["nodes"].as_array().unwrap().iter().map(|node| &node["id"]).collect::<Vec<_>>(), ["free"]);
    assert!(!saved.file["commonplace"].to_string().contains(&root), "a file does not name a card that it does not have");
    let again = saved.open().unwrap();
    assert!(again == canvas && again.root_id == root && again.document(&root).unwrap().is_pending);
    // Without the note, the file is an empty canvas.
    canvas.documents.shift_remove("free");
    assert!(portable::import(&portable::export(&canvas, &Default::default()).unwrap()).unwrap().0.documents.is_empty());
    assert!(read(write(&canvas, &canvas.updated_at)).unwrap() == canvas);
}

/// Puts the state between the content, where files had it before.
fn old(canvas: &Canvas) -> Value {
    let Saved { mut file, state } = Saved::of(canvas, &canvas.updated_at);
    file["commonplace"]["view_state"] = state["view_state"].clone();
    let root = file["nodes"].as_array().unwrap().iter().position(|node| node["id"] == canvas.root_id).unwrap();
    let waiting = state["waiting"].as_array().unwrap().iter().map(|pair| state["nodes"][pair[1].as_u64().unwrap() as usize].clone()).collect::<Vec<_>>();
    file["edges"].as_array_mut().unwrap().extend(waiting.iter().map(|node| json!({ "id": format!("to {}", node["id"]), "fromNode": node["parent"], "toNode": node["id"] })));
    let mut archive = json!({ "nodes": state["nodes"], "edges": [] });
    for name in IN_OLD_FILES {
        archive[name] = state[name].clone();
    }
    // The versions of this canvas are not looked at.
    for node in file["nodes"].as_array_mut().unwrap() {
        for (name, mark) in entries(&state["marks"][key_of(node)]) {
            node["commonplace"]["extensions"][name] = mark.clone();
        }
        node["commonplace"]["extensions"].as_object_mut().unwrap().shift_remove(VERSIONS);
    }
    file["nodes"][root]["commonplace"]["extensions"][ARCHIVE] = archive;
    file["nodes"].as_array_mut().unwrap().extend(waiting);
    file
}

#[test]
fn an_old_file_gives_the_app_the_words_of_the_person_and_nothing_of_agents() {
    let before = busy();
    let saved = Saved::from_file(old(&before));
    assert!(saved.is_old() && !Saved::from_file(Saved::of(&before, &Value::Null).file).is_old());
    let canvas = saved.open().unwrap();
    assert!(canvas.documents["waits"].is_pending && canvas.documents["on it"].parent_id.as_deref() == Some("waits"));
    assert_eq!((canvas.draft("a"), canvas.unsent(Field::Reader), &canvas.state.view_state), (Some(UNFINISHED), UNFINISHED, &before.state.view_state));
    assert!(!canvas.documents["c"].needs_reading() && canvas.documents["c"].extension("learn")["quiz"]["revealed"] == true);
    assert!(canvas.state.log.is_empty() && canvas.proposals().is_empty() && canvas.state.asking.is_empty());
    assert!(canvas.documents.values().all(|document| document.extension(WROTE).is_null()));
    assert!(!portable::export(&canvas, &Default::default()).unwrap().contains(UNFINISHED), "the next save takes it out");
    // A working copy is from this app, so all of it is there again.
    let canvas = read(old(&before)).unwrap();
    assert!(canvas.state.log == before.state.log && canvas.state.proposals == before.state.proposals);
}

#[test]
fn a_file_that_somebody_has_changed_gets_only_the_words_of_the_person() {
    let mut canvas = busy();
    let state = Saved::of(&canvas, &Value::Null).state;
    assert!(has_words(&state) && !has_words(&Saved::of(&Canvas::new("t", "x", None), &Value::Null).state));
    // Somebody has taken out the card that a question is about, and changed the one with the quiz.
    canvas = portable::import(&portable::export(&canvas, &Default::default()).unwrap()).unwrap().0;
    canvas.documents.retain(|id, _| *id != canvas.root_id);
    canvas.document_mut("c").unwrap().markdown = "Other words".into();
    let changed = Saved::of(&canvas, &Value::Null).with_state(state, true).open().unwrap();
    assert!(changed.documents["waits"].is_pending && changed.documents["waits"].parent_id.is_none());
    assert_eq!((changed.draft("a"), changed.unsent(Field::Reader)), (Some(UNFINISHED), UNFINISHED));
    assert!(changed.state.log.is_empty() && changed.proposals().is_empty() && changed.state.asking.is_empty() && !changed.documents["pdf"].is_transcribing());
    assert!(changed.documents["c"].extension("learn").is_null(), "it was about other words");
}

#[test]
fn a_file_cannot_bring_a_state_or_break_the_app() {
    let canvas = busy();
    let copy = write(&canvas, &Value::Null);
    let opened = Saved::from_file(copy.clone()).open().unwrap();
    assert!(opened.unsent(Field::Reader).is_empty() && opened.state.log.is_empty());
    for broken in [json!(1), json!([]), json!({ "nodes": 1 }), json!({ "nodes": [1] }), json!({ "commonplace": 1, "nodes": [] })] {
        assert!(Saved::from_file(broken.clone()).open().is_err() && read(broken).is_err());
    }
    // A damaged state never keeps the content away.
    for state in [json!(1), json!({ "waiting": [[0, 99], 1], "versions": 1, "marks": [], "nodes": [], "asking": { "a": { "state": "running" } } })] {
        let mut copy = copy.clone();
        copy["commonplace"][STATE] = state;
        assert_eq!(read(copy).unwrap().documents["a"].markdown, "a is one.");
    }
}

#[test]
fn the_title_of_an_unanswered_question_stays_in_the_app() {
    let canvas = crate::ingest::ask("Private question?").unwrap();
    let saved = Saved::of(&canvas, &canvas.updated_at);
    assert!(!saved.file.to_string().contains("Private question"));
    assert!(!portable::snapshot(&canvas, &Default::default()).contains("Private question"));
    assert_eq!(saved.open().unwrap().title, canvas.title);
}

#[test]
fn a_picture_attached_to_the_canvas_survives_another_app_opening_and_saving_it() {
    let mut canvas = Canvas::new("Plan", "No pictures in this text.", None);
    canvas.state.attachments.insert("map.png".into());
    let files = [("map.png".to_string(), vec![1])].into();
    let (other, files) = portable::import(&portable::export(&canvas, &files).unwrap()).unwrap();
    assert_eq!(portable::import(&portable::export(&other, &files).unwrap()).unwrap().1, files);
}

#[test]
fn an_imported_pdf_cannot_request_a_transcription() {
    let canvas = Canvas::new("PDF", "Partial", None);
    let mut file = Saved::of(&canvas, &Value::Null).file;
    file["nodes"][0]["commonplace"]["extensions"]["pdf"] = json!({
        "version": 2, "converting": true, "convert_request": true, "original_markdown": "Original"
    });
    let imported = Saved::from_file(file).open().unwrap();
    let pdf = &imported.documents[&canvas.root_id];
    assert_eq!(pdf.markdown, "Original");
    assert!(!pdf.is_transcribing());
    assert!(pdf.extension("pdf")["convert_request"].is_null());
}
