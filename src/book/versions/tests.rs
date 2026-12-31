use super::*;
use crate::book::{Ask, New, portable};

fn ask(canvas: &mut Canvas, id: &str, parent: Option<&str>) {
    canvas.ask(Ask { document_id: id.into(), parent_id: parent.map(str::to_string), question: format!("What is {id}?"), is_followup: true, position: (100., 50.), ..Default::default() }, "1").unwrap();
    canvas.answer(id, Some(id), Some(&format!("{id} is one.")), None);
}

/// A document from elsewhere with the question `a`, below it `b` with `c`, and `d`. `n` is a note on `a`, and `free` is a question on the canvas.
fn example() -> Canvas {
    let mut canvas = Canvas::new("Root", "Imported words.", None);
    let root = canvas.root_id.clone();
    ask(&mut canvas, "a", Some(&root));
    for (id, parent) in [("b", "a"), ("c", "b"), ("d", "a")] {
        ask(&mut canvas, id, Some(parent));
    }
    canvas.create(New { id: "n".into(), parent_id: Some("a".into()), markdown: "A note.".into(), is_note: true, ..Default::default() }, "1").unwrap();
    ask(&mut canvas, "free", None);
    canvas
}

fn again(canvas: &mut Canvas, id: &str, text: &str) {
    canvas.ask_again(id, false);
    assert_eq!(canvas.begin_ready("2"), [id]);
    canvas.answer(id, None, Some(text), None);
}

fn ids(canvas: &Canvas) -> Vec<&str> {
    canvas.documents.keys().skip(1).map(String::as_str).collect()
}

fn text<'a>(canvas: &'a Canvas, id: &str) -> &'a str {
    &canvas.document(id).unwrap().markdown
}

fn state(canvas: &Canvas, id: &str) -> Option<State> {
    canvas.asking(id).map(|asking| asking.state)
}

#[test]
fn only_questions_can_be_asked_again() {
    let mut canvas = example();
    canvas.set_origin("d", json!({ "web_root_question": "How?" }));
    let asks: Vec<&str> = canvas.documents.values().filter(|document| document.is_ask()).map(|document| document.id.as_str()).collect();
    assert_eq!(asks, ["a", "b", "c", "d", "free"]);
    assert_eq!((canvas.first_asks(), canvas.sibling_asks("b"), canvas.sibling_asks("a")), (vec!["a".to_string(), "free".into()], vec!["b".to_string(), "d".into()], vec!["a".to_string()]));
}

#[test]
fn an_old_answer_takes_the_cards_below_it_along_and_brings_them_back() {
    let mut canvas = example();
    let before = canvas.documents.clone();
    again(&mut canvas, "a", "a is two.");
    assert_eq!((ids(&canvas), text(&canvas, "a")), (vec!["a", "free"], "a is two."));
    ask(&mut canvas, "e", Some("a"));

    canvas.show_version("a", 0).unwrap();
    for id in ["b", "c", "d", "n"] {
        assert_eq!(canvas.documents[id], before[id]);
    }
    assert!(text(&canvas, "a") == "a is one." && canvas.document("e").is_none() && canvas.knows("e"));
    canvas.show_version("a", 1).unwrap();
    assert_eq!((ids(&canvas), text(&canvas, "a")), (vec!["a", "free", "e"], "a is two."));
    assert!(canvas.show_version("a", 2).is_err());
}

#[test]
fn a_third_answer_made_from_the_first_loses_none_of_the_others() {
    let mut canvas = example();
    again(&mut canvas, "a", "two");
    canvas.show_version("a", 0).unwrap();
    canvas.ask_again("a", false);
    canvas.begin_ready("3");
    assert_eq!(canvas.hidden_version("a", canvas.documents["a"].history.from).unwrap().markdown, "a is one.");
    canvas.answer("a", None, Some("three"), None);
    let all = |canvas: &Canvas| canvas.versions("a").iter().map(|document| document.markdown.clone()).collect::<Vec<_>>();
    assert_eq!(all(&canvas), ["a is one.", "two", "three"]);
    for version in [1, 0, 2, 1] {
        canvas.show_version("a", version).unwrap();
        assert_eq!((all(&canvas).len(), text(&canvas, "a")), (3, ["a is one.", "two", "three"][version]));
    }
}

#[test]
fn an_answer_that_never_comes_leaves_everything_as_it_was() {
    for branch in [false, true] {
        let mut canvas = example();
        let before = canvas.clone();
        canvas.set_draft("a", Some("Something else?"));
        canvas.ask_again("a", branch);
        canvas.begin_ready("2");
        let document = canvas.document("a").unwrap();
        assert!(document.is_pending && document.markdown.is_empty() && document.origin["question"] == "Something else?" && document.title == "Something else?");
        canvas.update("a", crate::book::Update { position: Some((110., 70.)), ..Default::default() });
        canvas.give_up_version("a");
        let document = canvas.document("a").unwrap();
        assert_eq!((document.markdown.as_str(), document.title.as_str(), document.position, document.history.count()), ("a is one.", "a", (110., 70.), 1));
        assert_eq!(document.origin, before.documents["a"].origin);
        assert_eq!((canvas.asking("a"), canvas.draft("a")), (Some(Asking { state: State::Failed, branch }), Some("Something else?")));
        assert_eq!((state(&canvas, "b"), canvas.documents.len()), (None, before.documents.len()));
        assert_eq!((text(&canvas, "b"), text(&canvas, "n")), ("b is one.", "A note."));
    }
}

#[test]
fn a_branch_is_asked_from_the_top_and_its_parts_do_not_wait_for_each_other() {
    let mut canvas = example();
    canvas.ask_again("a", true);
    assert_eq!(canvas.begin_ready("2"), ["a"]);
    assert!(canvas.begin_ready("2").is_empty(), "nothing below it is ready");
    assert_eq!((state(&canvas, "b"), text(&canvas, "b"), text(&canvas, "n")), (Some(State::Queued), "b is one.", "A note."));
    canvas.answer("a", None, Some("a is two."), None);
    assert_eq!(canvas.begin_ready("3"), ["b", "d"]);
    canvas.answer("b", None, Some("b is two."), None);
    assert_eq!(canvas.begin_ready("4"), ["c"], "it does not wait for d");
    // What stood below the first answer is in its version, as it was.
    canvas.answer("c", None, Some("c is two."), None);
    canvas.answer("d", None, Some("d is two."), None);
    assert!(["a", "b", "c", "d", "free"].iter().all(|id| canvas.asking(id).is_none()));
    canvas.show_version("a", 0).unwrap();
    assert_eq!(["b", "c", "d"].map(|id| text(&canvas, id)), ["b is one.", "c is one.", "d is one."]);
    canvas.show_version("a", 1).unwrap();
    assert_eq!(["b", "c", "d"].map(|id| text(&canvas, id)), ["b is two.", "c is two.", "d is two."]);
}

#[test]
fn a_question_without_its_passage_waits_and_the_others_go_on() {
    let mut canvas = example();
    canvas.set_origin("b", json!({ "question": "This?", "selected_text": "one", "anchor": { "offset_start": 5, "offset_end": 8 }, "branch_type": "selection" }));
    canvas.ask_again("a", true);
    canvas.begin_ready("2");
    canvas.answer("a", None, Some("a is two."), None);
    canvas.set_passage("b", None, None);
    assert_eq!(canvas.begin_ready("3"), ["d"]);
    assert_eq!((state(&canvas, "b"), state(&canvas, "c"), text(&canvas, "c")), (Some(State::Lost), Some(State::Queued), "c is one."));
    canvas.set_passage("b", Some(&json!({ "offset_start": 5, "offset_end": 8 })), Some("two"));
    canvas.ask_again("b", true);
    assert_eq!(canvas.begin_ready("4"), ["b"]);
    assert_eq!((state(&canvas, "c"), &canvas.documents["b"].origin["selected_text"]), (Some(State::Queued), &json!("two")));
}

#[test]
fn a_passage_is_unsettled_from_the_moment_its_text_changes_until_it_is_found() {
    let mut canvas = example();
    let place = |start: usize| json!({ "offset_start": start, "offset_end": start + 3 });
    let about = |place: Value| json!({ "question": "This?", "selected_text": "one", "anchor": place, "branch_type": "selection" });
    canvas.set_origin("b", about(place(5)));
    for id in ["a", "free"] {
        canvas.ask_again(id, true);
    }
    assert_eq!(canvas.begin_ready("2"), ["a", "free"]);
    canvas.answer("a", None, Some("Now one is two."), None);
    canvas.answer("free", None, Some("New."), None);
    assert_eq!(canvas.begin_ready("3"), ["d"], "b may be about words that are gone");
    // It stays like that in the file.
    let mut canvas = json_canvas::read(json_canvas::write(&canvas, &canvas.updated_at)).unwrap();
    assert!(canvas.begin_ready("3").is_empty() && canvas.lacks_passage("b") && canvas.document("b").unwrap().origin["anchor"].is_null());
    let first = canvas.unsettled().map(|(id, unsettled)| (id.to_string(), unsettled.clone())).collect::<Vec<_>>();
    assert_eq!(first, [("b".to_string(), Unsettled { anchor: place(5), version: Some(0) })]);
    assert_eq!(canvas.hidden_version("a", 0).unwrap().markdown, "a is one.");

    // A second change before the search is done still looks for the place in the first text.
    canvas.answer("d", None, None, None);
    assert!(canvas.edit_answer("a", "At last one.", "4"));
    assert_eq!(canvas.unsettled().next().unwrap().1, &first[0].1);
    // A search that knows nothing about the state of today says nothing.
    canvas.settle("b", &Unsettled { anchor: place(9), version: None }, Some(&place(0)));
    assert!(canvas.lacks_passage("b") && canvas.begin_ready("4").is_empty());
    canvas.settle("b", &first[0].1, Some(&place(8)));
    assert_eq!((canvas.begin_ready("5"), &canvas.document("b").unwrap().origin["anchor"]), (vec!["b".to_string()], &place(8)));
    canvas.settle("b", &first[0].1, None);
    assert_eq!(canvas.document("b").unwrap().origin["anchor"], place(8), "it was found already");
}

#[test]
fn a_change_by_hand_keeps_the_cards_and_gives_the_old_version_its_own() {
    let mut canvas = example();
    canvas.set_extension("a", "answer", json!({ "provider": "codex", "model": "m" }));
    assert!(!canvas.edit_answer("a", " a is one. ", "2") && !canvas.edit_answer("a", " ", "2") && !canvas.edit_answer("n", "Other", "2"));
    assert!(canvas.edit_answer("a", "a is mine.", "2"));
    assert_eq!((ids(&canvas), canvas.documents["a"].is_edited(), &canvas.documents["a"].extension("answer")["model"]), (vec!["a", "b", "c", "d", "n", "free"], true, &json!("m")));
    canvas.update("n", crate::book::Update { markdown: Some("Changed.".into()), ..Default::default() });
    canvas.take(&["d".into()]).unwrap();
    canvas.show_version("a", 0).unwrap();
    assert_eq!((text(&canvas, "a"), text(&canvas, "n"), text(&canvas, "d")), ("a is one.", "A note.", "d is one."));
    canvas.show_version("a", 1).unwrap();
    assert_eq!((text(&canvas, "a"), text(&canvas, "n"), canvas.document("d").is_none()), ("a is mine.", "Changed.", true));
}

#[test]
fn the_starting_document_takes_questions_on_the_canvas_along_and_leaves_notes_there() {
    let mut canvas = json_canvas::read(json!({})).unwrap();
    ask(&mut canvas, "root", None);
    canvas.title = "root".into();
    ask(&mut canvas, "a", Some("root"));
    ask(&mut canvas, "free", None);
    ask(&mut canvas, "below", Some("free"));
    canvas.create(New { id: "note".into(), markdown: "A source.".into(), is_note: true, ..Default::default() }, "1").unwrap();
    assert_eq!(canvas.documents["root"].whole_question(), "What is root?");
    canvas.set_draft("root", Some("Who?"));
    again(&mut canvas, "root", "New.");
    assert_eq!((ids(&canvas), &canvas.documents["root"].origin["web_root_question"], &canvas.documents["root"].origin["question"]), (vec!["note"], &json!("Who?"), &json!("Who?")));
    canvas.show_version("root", 0).unwrap();
    assert_eq!((ids(&canvas), canvas.title.as_str(), canvas.root_id.as_str()), (vec!["note", "a", "free", "below"], "root", "root"));
}

#[test]
fn a_quick_question_shows_what_it_says_and_becomes_the_persons_own() {
    let mut canvas = example();
    let quick = |id: &str, instruction: Option<&str>, question: &str| Ask { document_id: id.into(), parent_id: Some("a".into()), quick_question: Some("eli5".into()), instruction: instruction.map(str::to_string), question: question.into(), attachments: vec!["paste-1.png".into()], ..Default::default() };
    canvas.ask(quick("q", Some("Say it simply."), "And why?"), "1").unwrap();
    canvas.ask(quick("old", None, ""), "1").unwrap();
    assert_eq!((canvas.documents["q"].whole_question().as_str(), canvas.documents["old"].whole_question().as_str()), ("Say it simply.\n\nAnd why?", "Explain like I'm five."));
    canvas.answer("q", None, Some("Because."), None);
    let origin = canvas.documents["q"].origin.clone();
    canvas.set_draft("q", Some("Say it simply.\n\nAnd why?"));
    again(&mut canvas, "q", "So.");
    assert_eq!(canvas.documents["q"].origin, origin, "nothing was changed");
    canvas.set_draft("q", Some("Say it in one word."));
    again(&mut canvas, "q", "So.");
    let origin = &canvas.documents["q"].origin;
    assert_eq!((&origin["question"], &origin["lens"], &origin["instruction"], &origin["attachment_assets"]), (&json!("Say it in one word."), &Value::Null, &Value::Null, &json!(["paste-1.png"])));
    assert_eq!(canvas.versions("q")[1].origin["lens"], "eli5");
}

#[test]
fn versions_come_back_from_the_file_and_documents_they_share_are_written_once() {
    let mut canvas = example();
    canvas.create(New { id: "file".into(), parent_id: Some("c".into()), markdown: "![](asset:kept.png)".into(), is_note: true, ..Default::default() }, "1").unwrap();
    for round in 0..6 {
        canvas.edit_answer("a", &format!("Round {round}"), "2");
        canvas.edit_answer("b", &format!("Round {round}"), "2");
    }
    again(&mut canvas, "b", "Alone now.");
    canvas.set_draft("d", Some("Else?"));
    canvas.ask_again("d", true);
    let saved = json_canvas::write(&canvas, &canvas.updated_at);
    let read = json_canvas::read(saved.clone()).unwrap();
    assert!(read == canvas && read.asking("d") == canvas.asking("d") && read.draft("d") == Some("Else?"));
    assert_eq!(json_canvas::write(&read, &read.updated_at), saved);
    let archived = saved["nodes"][0]["commonplace"]["extensions"][ARCHIVE]["nodes"].as_array().unwrap();
    assert_eq!(archived.iter().filter(|document| document["id"] == "c").count(), 1, "it never changed");

    // A file that only a version shows stays, and a page to share has no versions.
    assert!(canvas.document("file").is_none());
    let removed = canvas.take(&["n".into()]).unwrap();
    assert!(canvas.orphaned_assets(&removed).is_empty());
    let removed = canvas.take(&canvas.branch("a")).unwrap();
    assert_eq!(canvas.orphaned_assets(&removed), ["kept.png"]);
    let page = portable::snapshot(&read, &Default::default());
    assert!(!page.contains("Round 2") && page.contains("Alone now."));
}

#[test]
fn connections_of_another_app_wait_with_their_cards() {
    let card = |id: &str| json!({ "id": id, "type": "text", "text": id, "x": 0, "y": 0, "width": 200, "height": 80, "color": "3" });
    let mut ask = card("a");
    ask["commonplace"] = json!({ "origin": { "question": "Why?" } });
    let edge = |id: &str, from: &str, to: &str| json!({ "id": id, "fromNode": from, "toNode": to, "label": "see" });
    let mut canvas = json_canvas::read(json!({ "nodes": [card("r"), ask, card("x")], "edges": [edge("1", "r", "a"), edge("2", "a", "x")] })).unwrap();
    again(&mut canvas, "a", "New.");
    let saved = json_canvas::write(&canvas, &Value::Null);
    assert_eq!((saved["nodes"].as_array().unwrap().len(), saved["edges"].as_array().unwrap().len()), (2, 1));
    let mut canvas = json_canvas::read(saved).unwrap();
    canvas.show_version("a", 0).unwrap();
    let saved = json_canvas::write(&canvas, &Value::Null);
    assert_eq!((&saved["nodes"][2]["color"], &saved["edges"][1]), (&json!("3"), &edge("2", "a", "x")));
}

#[test]
fn an_app_that_ended_in_the_middle_brings_the_old_answer_back() {
    let mut canvas = example();
    assert!(!canvas.give_up_unfinished());
    canvas.ask_again("a", true);
    canvas.begin_ready("2");
    canvas.progress("a", "Half of", None);
    let mut read = json_canvas::read(json_canvas::write(&canvas, &canvas.updated_at)).unwrap();
    assert!(read.give_up_unfinished());
    assert_eq!((text(&read, "a"), state(&read, "a"), state(&read, "b")), ("a is one.", Some(State::Failed), None));
}

#[test]
fn every_version_has_the_height_that_was_chosen_for_the_card() {
    let mut canvas = example();
    again(&mut canvas, "a", "two");
    canvas.resize("a", (500., 900.));
    again(&mut canvas, "a", "three");
    assert!(canvas.documents["a"].has_fixed_height(), "a new answer");
    canvas.show_version("a", 0).unwrap();
    assert_eq!((canvas.documents["a"].size, canvas.documents["a"].has_fixed_height()), (Some((500., 900.)), true), "an old one");
    assert!(!canvas.documents["d"].has_fixed_height());
}

#[test]
fn a_version_comes_back_where_the_card_is_now() {
    let mut canvas = example();
    let stack = json!({ "collapse_stack": { "version": 1, "positions": { "b": { "x": 5, "y": 6 } } }, "pin": { "x": 1 } });
    canvas.set_extension("a", "canvas", stack);
    again(&mut canvas, "a", "two");
    canvas.set_extension("a", "canvas", json!({}));
    canvas.update("a", crate::book::Update { position: Some((300., 40.)), size: Some((500., 400.)), ..Default::default() });
    canvas.show_version("a", 0).unwrap();
    assert_eq!((canvas.documents["a"].position, canvas.documents["a"].size, canvas.documents["b"].position), ((300., 40.), Some((500., 400.)), (300., 40.)));
    assert_eq!(canvas.documents["a"].extension("canvas"), &json!({ "collapse_stack": { "version": 1, "positions": { "b": { "x": 205., "y": -4. } } } }));
}

#[test]
fn a_broken_archive_is_refused() {
    let mut canvas = example();
    again(&mut canvas, "a", "two");
    let mut saved = json_canvas::write(&canvas, &Value::Null);
    saved["nodes"][1]["commonplace"]["extensions"][VERSIONS]["others"][0]["node"] = 99.into();
    assert_eq!(json_canvas::read(saved).unwrap_err().to_string(), "Persisted versions are invalid");
}

#[test]
fn a_running_answer_without_the_version_before_it_is_only_unanswered() {
    let mut canvas = example();
    canvas.ask_again("a", false);
    canvas.begin_ready("2");
    let mut file: Value = serde_json::from_str(&portable::export(&canvas, &Default::default()).unwrap()).unwrap();
    for document in file["nodes"].as_array_mut().unwrap() {
        document["commonplace"]["extensions"].as_object_mut().unwrap().shift_remove(VERSIONS);
    }
    let mut canvas = portable::import(&file.to_string()).unwrap().0;
    assert!(!canvas.give_up_unfinished());
    assert_eq!((state(&canvas, "a"), canvas.document("a").unwrap().is_pending), (None, true));
}

#[test]
fn each_version_keeps_its_own_draft_after_reopening() {
    let mut canvas = example();
    again(&mut canvas, "a", "Two.");
    canvas.set_draft("a", Some("Second?"));
    canvas.show_version("a", 0).unwrap();
    assert_eq!(canvas.draft("a"), None);
    canvas.set_draft("a", Some("First?"));
    canvas.show_version("a", 1).unwrap();
    assert_eq!(canvas.draft("a"), Some("Second?"));

    assert!(canvas.edit_answer("a", "By hand.", "3"));
    assert_eq!(canvas.draft("a"), None);
    let mut canvas = json_canvas::read(json_canvas::write(&canvas, &canvas.updated_at)).unwrap();
    canvas.show_version("a", 0).unwrap();
    assert_eq!(canvas.draft("a"), Some("First?"));
    again(&mut canvas, "a", "Four.");
    assert_eq!(canvas.documents["a"].whole_question(), "First?");
    assert_eq!(canvas.draft("a"), None);
    canvas.show_version("a", 0).unwrap();
    assert_eq!(canvas.draft("a"), None);
    canvas.show_version("a", 1).unwrap();
    assert_eq!(canvas.draft("a"), Some("Second?"));
}

#[test]
fn an_answer_clears_only_the_words_that_were_sent() {
    let mut canvas = example();
    canvas.set_draft("a", Some("Sent?"));
    canvas.ask_again("a", false);
    canvas.begin_ready("2");
    canvas.set_draft("a", Some("Later?"));
    canvas.answer("a", None, Some("Yes."), None);
    assert_eq!(canvas.draft("a"), Some("Later?"));
}

#[test]
fn a_version_keeps_the_drafts_of_the_cards_below_it() {
    let mut canvas = example();
    assert!(canvas.edit_answer("a", "By hand.", "2"));
    canvas.set_draft("b", Some("New b?"));
    canvas.show_version("a", 0).unwrap();
    assert_eq!(canvas.draft("b"), None, "it was written below the newer version");
    canvas.set_draft("c", Some("Old c?"));
    let mut canvas = json_canvas::read(json_canvas::write(&canvas, &canvas.updated_at)).unwrap();
    // The cards below go away with the version before, and come back when there is no new answer.
    canvas.ask_again("a", false);
    assert_eq!((canvas.begin_ready("3"), canvas.draft("c")), (vec!["a".to_string()], None));
    canvas.give_up_version("a");
    assert_eq!(canvas.draft("c"), Some("Old c?"));

    canvas.show_version("a", 1).unwrap();
    assert_eq!((canvas.draft("b"), canvas.draft("c")), (Some("New b?"), None));
    // With its branch the cards stay, and so do their drafts.
    assert!(canvas.edit_answer("a", "By hand again.", "4"));
    assert_eq!(canvas.draft("b"), Some("New b?"));
    canvas.show_version("a", 0).unwrap();
    assert_eq!((canvas.draft("b"), canvas.draft("c")), (None, Some("Old c?")));
}
