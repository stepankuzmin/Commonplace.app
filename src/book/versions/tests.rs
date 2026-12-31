use super::*;
use crate::book::{Ask, New, portable};

fn ask(book: &mut Book, id: &str, parent: Option<&str>) {
    book.ask(Ask { node_id: id.into(), parent_id: parent.map(str::to_string), question: format!("What is {id}?"), is_followup: true, position: (100., 50.), ..Default::default() }, "1").unwrap();
    book.answer(id, Some(id), Some(&format!("{id} is one.")), None);
}

/// A document from elsewhere with the question `a`, below it `b` with `c`, and `d`. `n` is a note on `a`, and `free` is a question on the canvas.
fn example() -> Book {
    let mut book = Book::new("Root", "Imported words.", None);
    let root = book.root_id.clone();
    ask(&mut book, "a", Some(&root));
    for (id, parent) in [("b", "a"), ("c", "b"), ("d", "a")] {
        ask(&mut book, id, Some(parent));
    }
    book.create(New { id: "n".into(), parent_id: Some("a".into()), markdown: "A note.".into(), is_note: true, ..Default::default() }, "1").unwrap();
    ask(&mut book, "free", None);
    book
}

fn again(book: &mut Book, id: &str, text: &str) {
    book.ask_again(id, false);
    assert_eq!(book.begin_ready("2"), [id]);
    book.answer(id, None, Some(text), None);
}

fn ids(book: &Book) -> Vec<&str> {
    book.nodes.keys().skip(1).map(String::as_str).collect()
}

fn text<'a>(book: &'a Book, id: &str) -> &'a str {
    &book.node(id).unwrap().markdown
}

fn state(book: &Book, id: &str) -> Option<State> {
    book.asking(id).map(|asking| asking.state)
}

#[test]
fn only_questions_can_be_asked_again() {
    let mut book = example();
    book.set_origin("d", json!({ "web_root_question": "How?" }));
    let asks: Vec<&str> = book.nodes.values().filter(|node| node.is_ask()).map(|node| node.id.as_str()).collect();
    assert_eq!(asks, ["a", "b", "c", "d", "free"]);
    assert_eq!((book.first_asks(), book.sibling_asks("b"), book.sibling_asks("a")), (vec!["a".to_string(), "free".into()], vec!["b".to_string(), "d".into()], vec!["a".to_string()]));
}

#[test]
fn an_old_answer_takes_the_cards_below_it_along_and_brings_them_back() {
    let mut book = example();
    let before = book.nodes.clone();
    again(&mut book, "a", "a is two.");
    assert_eq!((ids(&book), text(&book, "a")), (vec!["a", "free"], "a is two."));
    ask(&mut book, "e", Some("a"));

    book.show_version("a", 0).unwrap();
    for id in ["b", "c", "d", "n"] {
        assert_eq!(book.nodes[id], before[id]);
    }
    assert!(text(&book, "a") == "a is one." && book.node("e").is_none() && book.knows("e"));
    book.show_version("a", 1).unwrap();
    assert_eq!((ids(&book), text(&book, "a")), (vec!["a", "free", "e"], "a is two."));
    assert!(book.show_version("a", 2).is_err());
}

#[test]
fn a_third_answer_made_from_the_first_loses_none_of_the_others() {
    let mut book = example();
    again(&mut book, "a", "two");
    book.show_version("a", 0).unwrap();
    book.ask_again("a", false);
    book.begin_ready("3");
    assert_eq!(book.hidden_version("a", book.nodes["a"].history.from).unwrap().markdown, "a is one.");
    book.answer("a", None, Some("three"), None);
    let all = |book: &Book| book.versions("a").iter().map(|node| node.markdown.clone()).collect::<Vec<_>>();
    assert_eq!(all(&book), ["a is one.", "two", "three"]);
    for version in [1, 0, 2, 1] {
        book.show_version("a", version).unwrap();
        assert_eq!((all(&book).len(), text(&book, "a")), (3, ["a is one.", "two", "three"][version]));
    }
}

#[test]
fn an_answer_that_never_comes_leaves_everything_as_it_was() {
    for branch in [false, true] {
        let mut book = example();
        let before = book.clone();
        book.set_draft("a", Some("Something else?"));
        book.ask_again("a", branch);
        book.begin_ready("2");
        let node = book.node("a").unwrap();
        assert!(node.is_pending && node.markdown.is_empty() && node.origin["question"] == "Something else?" && node.title == "Something else?");
        book.update("a", crate::book::Update { position: Some((110., 70.)), ..Default::default() });
        book.give_up_version("a");
        let node = book.node("a").unwrap();
        assert_eq!((node.markdown.as_str(), node.title.as_str(), node.position, node.history.count()), ("a is one.", "a", (110., 70.), 1));
        assert_eq!(node.origin, before.nodes["a"].origin);
        assert_eq!((book.asking("a"), book.draft("a")), (Some(Asking { state: State::Failed, branch }), Some("Something else?")));
        assert_eq!((state(&book, "b"), book.nodes.len()), (None, before.nodes.len()));
        assert_eq!((text(&book, "b"), text(&book, "n")), ("b is one.", "A note."));
    }
}

#[test]
fn a_branch_is_asked_from_the_top_and_its_parts_do_not_wait_for_each_other() {
    let mut book = example();
    book.ask_again("a", true);
    assert_eq!(book.begin_ready("2"), ["a"]);
    assert!(book.begin_ready("2").is_empty(), "nothing below it is ready");
    assert_eq!((state(&book, "b"), text(&book, "b"), text(&book, "n")), (Some(State::Queued), "b is one.", "A note."));
    book.answer("a", None, Some("a is two."), None);
    assert_eq!(book.begin_ready("3"), ["b", "d"]);
    book.answer("b", None, Some("b is two."), None);
    assert_eq!(book.begin_ready("4"), ["c"], "it does not wait for d");
    // What stood below the first answer is in its version, as it was.
    book.answer("c", None, Some("c is two."), None);
    book.answer("d", None, Some("d is two."), None);
    assert!(["a", "b", "c", "d", "free"].iter().all(|id| book.asking(id).is_none()));
    book.show_version("a", 0).unwrap();
    assert_eq!(["b", "c", "d"].map(|id| text(&book, id)), ["b is one.", "c is one.", "d is one."]);
    book.show_version("a", 1).unwrap();
    assert_eq!(["b", "c", "d"].map(|id| text(&book, id)), ["b is two.", "c is two.", "d is two."]);
}

#[test]
fn a_question_without_its_passage_waits_and_the_others_go_on() {
    let mut book = example();
    book.set_origin("b", json!({ "question": "This?", "selected_text": "one", "anchor": { "offset_start": 5, "offset_end": 8 }, "branch_type": "selection" }));
    book.ask_again("a", true);
    book.begin_ready("2");
    book.answer("a", None, Some("a is two."), None);
    book.set_passage("b", None, None);
    assert_eq!(book.begin_ready("3"), ["d"]);
    assert_eq!((state(&book, "b"), state(&book, "c"), text(&book, "c")), (Some(State::Lost), Some(State::Queued), "c is one."));
    book.set_passage("b", Some(&json!({ "offset_start": 5, "offset_end": 8 })), Some("two"));
    book.ask_again("b", true);
    assert_eq!(book.begin_ready("4"), ["b"]);
    assert_eq!((state(&book, "c"), &book.nodes["b"].origin["selected_text"]), (Some(State::Queued), &json!("two")));
}

#[test]
fn a_passage_is_unsettled_from_the_moment_its_text_changes_until_it_is_found() {
    let mut book = example();
    let place = |start: usize| json!({ "offset_start": start, "offset_end": start + 3 });
    let about = |place: Value| json!({ "question": "This?", "selected_text": "one", "anchor": place, "branch_type": "selection" });
    book.set_origin("b", about(place(5)));
    for id in ["a", "free"] {
        book.ask_again(id, true);
    }
    assert_eq!(book.begin_ready("2"), ["a", "free"]);
    book.answer("a", None, Some("Now one is two."), None);
    book.answer("free", None, Some("New."), None);
    assert_eq!(book.begin_ready("3"), ["d"], "b may be about words that are gone");
    // It stays like that in the file.
    let mut book = json_canvas::read(json_canvas::write(&book, &book.updated_at)).unwrap();
    assert!(book.begin_ready("3").is_empty() && book.lacks_passage("b") && book.node("b").unwrap().origin["anchor"].is_null());
    let first = book.unsettled().map(|(id, unsettled)| (id.to_string(), unsettled.clone())).collect::<Vec<_>>();
    assert_eq!(first, [("b".to_string(), Unsettled { anchor: place(5), version: Some(0) })]);
    assert_eq!(book.hidden_version("a", 0).unwrap().markdown, "a is one.");

    // A second change before the search is done still looks for the place in the first text.
    book.answer("d", None, None, None);
    assert!(book.edit_answer("a", "At last one.", "4"));
    assert_eq!(book.unsettled().next().unwrap().1, &first[0].1);
    // A search that knows nothing about the state of today says nothing.
    book.settle("b", &Unsettled { anchor: place(9), version: None }, Some(&place(0)));
    assert!(book.lacks_passage("b") && book.begin_ready("4").is_empty());
    book.settle("b", &first[0].1, Some(&place(8)));
    assert_eq!((book.begin_ready("5"), &book.node("b").unwrap().origin["anchor"]), (vec!["b".to_string()], &place(8)));
    book.settle("b", &first[0].1, None);
    assert_eq!(book.node("b").unwrap().origin["anchor"], place(8), "it was found already");
}

#[test]
fn a_change_by_hand_keeps_the_cards_and_gives_the_old_version_its_own() {
    let mut book = example();
    book.set_extension("a", "answer", json!({ "provider": "codex", "model": "m" }));
    assert!(!book.edit_answer("a", " a is one. ", "2") && !book.edit_answer("a", " ", "2") && !book.edit_answer("n", "Other", "2"));
    assert!(book.edit_answer("a", "a is mine.", "2"));
    assert_eq!((ids(&book), book.nodes["a"].is_edited(), &book.nodes["a"].extension("answer")["model"]), (vec!["a", "b", "c", "d", "n", "free"], true, &json!("m")));
    book.update("n", crate::book::Update { markdown: Some("Changed.".into()), ..Default::default() });
    book.take(&["d".into()]).unwrap();
    book.show_version("a", 0).unwrap();
    assert_eq!((text(&book, "a"), text(&book, "n"), text(&book, "d")), ("a is one.", "A note.", "d is one."));
    book.show_version("a", 1).unwrap();
    assert_eq!((text(&book, "a"), text(&book, "n"), book.node("d").is_none()), ("a is mine.", "Changed.", true));
}

#[test]
fn the_first_document_takes_questions_on_the_canvas_along_and_leaves_notes_there() {
    let mut book = json_canvas::read(json!({})).unwrap();
    ask(&mut book, "root", None);
    book.title = "root".into();
    ask(&mut book, "a", Some("root"));
    ask(&mut book, "free", None);
    ask(&mut book, "below", Some("free"));
    book.create(New { id: "note".into(), markdown: "A source.".into(), is_note: true, ..Default::default() }, "1").unwrap();
    assert_eq!(book.nodes["root"].whole_question(), "What is root?");
    book.set_draft("root", Some("Who?"));
    again(&mut book, "root", "New.");
    assert_eq!((ids(&book), &book.nodes["root"].origin["web_root_question"], &book.nodes["root"].origin["question"]), (vec!["note"], &json!("Who?"), &json!("Who?")));
    book.show_version("root", 0).unwrap();
    assert_eq!((ids(&book), book.title.as_str(), book.root_id.as_str()), (vec!["note", "a", "free", "below"], "root", "root"));
}

#[test]
fn a_quick_question_shows_what_it_says_and_becomes_the_persons_own() {
    let mut book = example();
    let quick = |id: &str, instruction: Option<&str>, question: &str| Ask { node_id: id.into(), parent_id: Some("a".into()), lens: Some("eli5".into()), instruction: instruction.map(str::to_string), question: question.into(), attachments: vec!["paste-1.png".into()], ..Default::default() };
    book.ask(quick("q", Some("Say it simply."), "And why?"), "1").unwrap();
    book.ask(quick("old", None, ""), "1").unwrap();
    assert_eq!((book.nodes["q"].whole_question().as_str(), book.nodes["old"].whole_question().as_str()), ("Say it simply.\n\nAnd why?", "Explain like I'm five."));
    book.answer("q", None, Some("Because."), None);
    let origin = book.nodes["q"].origin.clone();
    book.set_draft("q", Some("Say it simply.\n\nAnd why?"));
    again(&mut book, "q", "So.");
    assert_eq!(book.nodes["q"].origin, origin, "nothing was changed");
    book.set_draft("q", Some("Say it in one word."));
    again(&mut book, "q", "So.");
    let origin = &book.nodes["q"].origin;
    assert_eq!((&origin["question"], &origin["lens"], &origin["instruction"], &origin["attachment_assets"]), (&json!("Say it in one word."), &Value::Null, &Value::Null, &json!(["paste-1.png"])));
    assert_eq!(book.versions("q")[1].origin["lens"], "eli5");
}

#[test]
fn versions_come_back_from_the_file_and_nodes_they_share_are_written_once() {
    let mut book = example();
    book.create(New { id: "file".into(), parent_id: Some("c".into()), markdown: "![](asset:kept.png)".into(), is_note: true, ..Default::default() }, "1").unwrap();
    for round in 0..6 {
        book.edit_answer("a", &format!("Round {round}"), "2");
        book.edit_answer("b", &format!("Round {round}"), "2");
    }
    again(&mut book, "b", "Alone now.");
    book.set_draft("d", Some("Else?"));
    book.ask_again("d", true);
    let saved = json_canvas::write(&book, &book.updated_at);
    let read = json_canvas::read(saved.clone()).unwrap();
    assert!(read == book && read.asking("d") == book.asking("d") && read.draft("d") == Some("Else?"));
    assert_eq!(json_canvas::write(&read, &read.updated_at), saved);
    let archived = saved["nodes"][0]["commonplace"]["extensions"][ARCHIVE]["nodes"].as_array().unwrap();
    assert_eq!(archived.iter().filter(|node| node["id"] == "c").count(), 1, "it never changed");

    // A file that only a version shows stays, and a page to share has no versions.
    assert!(book.node("file").is_none());
    let removed = book.take(&["n".into()]).unwrap();
    assert!(book.orphaned_assets(&removed).is_empty());
    let removed = book.take(&book.subtree("a")).unwrap();
    assert_eq!(book.orphaned_assets(&removed), ["kept.png"]);
    let page = portable::snapshot(&read, &Default::default());
    assert!(!page.contains("Round 2") && page.contains("Alone now."));
}

#[test]
fn connections_of_another_app_wait_with_their_cards() {
    let card = |id: &str| json!({ "id": id, "type": "text", "text": id, "x": 0, "y": 0, "width": 200, "height": 80, "color": "3" });
    let mut ask = card("a");
    ask["commonplace"] = json!({ "origin": { "question": "Why?" } });
    let edge = |id: &str, from: &str, to: &str| json!({ "id": id, "fromNode": from, "toNode": to, "label": "see" });
    let mut book = json_canvas::read(json!({ "nodes": [card("r"), ask, card("x")], "edges": [edge("1", "r", "a"), edge("2", "a", "x")] })).unwrap();
    again(&mut book, "a", "New.");
    let saved = json_canvas::write(&book, &Value::Null);
    assert_eq!((saved["nodes"].as_array().unwrap().len(), saved["edges"].as_array().unwrap().len()), (2, 1));
    let mut book = json_canvas::read(saved).unwrap();
    book.show_version("a", 0).unwrap();
    let saved = json_canvas::write(&book, &Value::Null);
    assert_eq!((&saved["nodes"][2]["color"], &saved["edges"][1]), (&json!("3"), &edge("2", "a", "x")));
}

#[test]
fn an_app_that_ended_in_the_middle_brings_the_old_answer_back() {
    let mut book = example();
    assert!(!book.give_up_unfinished());
    book.ask_again("a", true);
    book.begin_ready("2");
    book.progress("a", "Half of", None);
    let mut read = json_canvas::read(json_canvas::write(&book, &book.updated_at)).unwrap();
    assert!(read.give_up_unfinished());
    assert_eq!((text(&read, "a"), state(&read, "a"), state(&read, "b")), ("a is one.", Some(State::Failed), None));
}

#[test]
fn every_version_has_the_height_that_was_chosen_for_the_card() {
    let mut book = example();
    again(&mut book, "a", "two");
    book.resize("a", (500., 900.));
    again(&mut book, "a", "three");
    assert!(book.nodes["a"].has_fixed_height(), "a new answer");
    book.show_version("a", 0).unwrap();
    assert_eq!((book.nodes["a"].size, book.nodes["a"].has_fixed_height()), (Some((500., 900.)), true), "an old one");
    assert!(!book.nodes["d"].has_fixed_height());
}

#[test]
fn a_version_comes_back_where_the_card_is_now() {
    let mut book = example();
    let stack = json!({ "collapse_stack": { "version": 1, "positions": { "b": { "x": 5, "y": 6 } } }, "pin": { "x": 1 } });
    book.set_extension("a", "canvas", stack);
    again(&mut book, "a", "two");
    book.set_extension("a", "canvas", json!({}));
    book.update("a", crate::book::Update { position: Some((300., 40.)), size: Some((500., 400.)), ..Default::default() });
    book.show_version("a", 0).unwrap();
    assert_eq!((book.nodes["a"].position, book.nodes["a"].size, book.nodes["b"].position), ((300., 40.), Some((500., 400.)), (300., 40.)));
    assert_eq!(book.nodes["a"].extension("canvas"), &json!({ "collapse_stack": { "version": 1, "positions": { "b": { "x": 205., "y": -4. } } } }));
}

#[test]
fn a_broken_archive_is_refused() {
    let mut book = example();
    again(&mut book, "a", "two");
    let mut saved = json_canvas::write(&book, &Value::Null);
    saved["nodes"][1]["commonplace"]["extensions"][VERSIONS]["others"][0]["node"] = 99.into();
    assert_eq!(json_canvas::read(saved).unwrap_err().to_string(), "Persisted versions are invalid");
}

#[test]
fn a_running_answer_without_the_version_before_it_is_only_unanswered() {
    let mut book = example();
    book.ask_again("a", false);
    book.begin_ready("2");
    let mut file: Value = serde_json::from_str(&portable::export(&book, &Default::default()).unwrap()).unwrap();
    for node in file["nodes"].as_array_mut().unwrap() {
        node["commonplace"]["extensions"].as_object_mut().unwrap().shift_remove(VERSIONS);
    }
    let mut book = portable::import(&file.to_string()).unwrap().0;
    assert!(!book.give_up_unfinished());
    assert_eq!((state(&book, "a"), book.node("a").unwrap().is_pending), (None, true));
}

#[test]
fn each_version_keeps_its_own_draft_after_reopening() {
    let mut book = example();
    again(&mut book, "a", "Two.");
    book.set_draft("a", Some("Second?"));
    book.show_version("a", 0).unwrap();
    assert_eq!(book.draft("a"), None);
    book.set_draft("a", Some("First?"));
    book.show_version("a", 1).unwrap();
    assert_eq!(book.draft("a"), Some("Second?"));

    assert!(book.edit_answer("a", "By hand.", "3"));
    assert_eq!(book.draft("a"), None);
    let mut book = json_canvas::read(json_canvas::write(&book, &book.updated_at)).unwrap();
    book.show_version("a", 0).unwrap();
    assert_eq!(book.draft("a"), Some("First?"));
    again(&mut book, "a", "Four.");
    assert_eq!(book.nodes["a"].whole_question(), "First?");
    assert_eq!(book.draft("a"), None);
    book.show_version("a", 0).unwrap();
    assert_eq!(book.draft("a"), None);
    book.show_version("a", 1).unwrap();
    assert_eq!(book.draft("a"), Some("Second?"));
}

#[test]
fn an_answer_clears_only_the_words_that_were_sent() {
    let mut book = example();
    book.set_draft("a", Some("Sent?"));
    book.ask_again("a", false);
    book.begin_ready("2");
    book.set_draft("a", Some("Later?"));
    book.answer("a", None, Some("Yes."), None);
    assert_eq!(book.draft("a"), Some("Later?"));
}

#[test]
fn a_version_keeps_the_drafts_of_the_cards_below_it() {
    let mut book = example();
    assert!(book.edit_answer("a", "By hand.", "2"));
    book.set_draft("b", Some("New b?"));
    book.show_version("a", 0).unwrap();
    assert_eq!(book.draft("b"), None, "it was written below the newer version");
    book.set_draft("c", Some("Old c?"));
    let mut book = json_canvas::read(json_canvas::write(&book, &book.updated_at)).unwrap();
    // The cards below go away with the version before, and come back when there is no new answer.
    book.ask_again("a", false);
    assert_eq!((book.begin_ready("3"), book.draft("c")), (vec!["a".to_string()], None));
    book.give_up_version("a");
    assert_eq!(book.draft("c"), Some("Old c?"));

    book.show_version("a", 1).unwrap();
    assert_eq!((book.draft("b"), book.draft("c")), (Some("New b?"), None));
    // With its branch the cards stay, and so do their drafts.
    assert!(book.edit_answer("a", "By hand again.", "4"));
    assert_eq!(book.draft("b"), Some("New b?"));
    book.show_version("a", 0).unwrap();
    assert_eq!((book.draft("b"), book.draft("c")), (None, Some("Old c?")));
}
