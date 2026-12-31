use super::*;
use crate::book::{Ask, New, Update, json_canvas};

fn card(id: &str, parent: Option<&str>, text: &str, position: (f64, f64)) -> New {
    New { id: id.into(), parent_id: parent.map(str::to_string), title: Some(id.to_uppercase()), markdown: text.into(), position, size: Some((100., 50.)), ..Default::default() }
}

/// A plan with two bids, a note on one of them, and a question.
fn plan() -> Canvas {
    let mut canvas = Canvas::new("Plan", "Choose a bid.", None);
    let root = canvas.root_id.clone();
    canvas.create(card("east", Some(&root), "18 before freight", (600., 0.)), "1").unwrap();
    canvas.create(card("west", Some(&root), "25 delivered", (600., 200.)), "2").unwrap();
    canvas.create(New { is_note: true, is_docked: true, ..card("freight", Some("east"), "Ask about freight", (0., 0.)) }, "3").unwrap();
    canvas.ask(Ask { document_id: "why".into(), parent_id: Some("east".into()), selected_text: "18".into(), question: "Per ton?".into(), position: (900., 0.), ..Default::default() }, "4").unwrap();
    canvas
}

fn ids(result: &Value) -> Vec<&str> {
    result["rows"].as_array().unwrap().iter().map(|row| row[0].as_str().or(row["id"].as_str()).unwrap()).collect()
}

/// Reads every page and returns the rows of each.
fn pages(canvas: &Canvas, args: Value) -> Vec<Vec<Value>> {
    let (mut pages, mut args) = (vec![], args);
    loop {
        let result = read(canvas, &args).unwrap();
        pages.push(result["rows"].as_array().unwrap().clone());
        match result["cursor"].as_str() {
            Some(cursor) => args["cursor"] = cursor.into(),
            None => return pages,
        }
    }
}

#[test]
fn the_map_has_every_card_with_its_parent_and_place() {
    let canvas = plan();
    let map = read(&canvas, &json!({ "canvas": canvas.id })).unwrap();
    assert_eq!(map["columns"], json!(COLUMNS));
    assert_eq!(ids(&map), [canvas.root_id.as_str(), "east", "freight", "why", "west"], "a branch at a time");
    assert_eq!(map["rows"][1], json!(["east", canvas.root_id, "EAST", "document", 600, 0, 100, 50, false]));
    assert_eq!((&map["rows"][2][3], &map["rows"][3][3]), (&json!("margin note"), &json!("waiting question")));
    let part = read(&canvas, &json!({ "canvas": canvas.id, "area": { "x": 650, "y": 40, "width": 10, "height": 170 } })).unwrap();
    assert_eq!(ids(&part), ["east", "west"], "a docked note has no place");
}

#[test]
fn near_cards_come_by_distance_and_not_by_parent() {
    let canvas = plan();
    let near = read(&canvas, &json!({ "canvas": canvas.id, "view": "near", "ids": [" 'west' "] })).unwrap();
    assert_eq!(ids(&near), ["west", &canvas.root_id, "east", "why"]);
}

#[test]
fn texts_come_with_what_they_are_about() {
    let canvas = plan();
    let way = read(&canvas, &json!({ "canvas": canvas.id, "view": "ancestors", "ids": ["why"] })).unwrap();
    assert_eq!(ids(&way), [&canvas.root_id, "east", "why"]);
    assert_eq!((&way["rows"][1]["text"], &way["rows"][2]["on_words"], &way["rows"][2]["question"]), (&json!("18 before freight"), &json!("18"), &json!("Per ton?")));
    let branch = read(&canvas, &json!({ "canvas": canvas.id, "view": "branch", "ids": ["east"] })).unwrap();
    assert_eq!(ids(&branch), ["east", "freight", "why"]);
    let refused = |args: Value| read(&canvas, &args).unwrap_err().code;
    assert_eq!(refused(json!({ "ids": ["north"] })), "missing_source");
    assert_eq!(refused(json!({ "view": "branch", "ids": ["east", "west"] })), "invalid_action");
    assert_eq!(refused(json!({ "view": "body" })), "invalid_action");
}

#[test]
fn every_version_can_be_read() {
    let mut canvas = plan();
    canvas.answer("why", Some("Per ton"), Some("Yes, per ton."), None);
    assert!(canvas.edit_answer("why", "Per load.", "5"));
    let versions = read(&canvas, &json!({ "view": "versions", "ids": ["why"] })).unwrap();
    let row = |at: usize, name: &str| versions["rows"][at][name].clone();
    assert_eq!((row(0, "text"), row(0, "shown"), row(1, "text"), row(1, "shown")), (json!("Yes, per ton."), json!(false), json!("Per load."), Value::Null));
    let first = read(&canvas, &json!({ "ids": ["why"], "version": row(0, "version") })).unwrap();
    assert_eq!(first["rows"][0]["text"], "Yes, per ton.");
    assert_eq!(read(&canvas, &json!({ "ids": ["why"], "version": "none" })).unwrap_err().code, "missing_source");
}

#[test]
fn a_card_below_an_older_answer_can_still_be_read() {
    let mut canvas = plan();
    canvas.answer("why", None, Some("Per ton."), None);
    canvas.create(card("detail", Some("why"), "A detail", (0., 0.)), "5").unwrap();
    canvas.set_passage("why", Some(&json!({ "offset_start": 0, "offset_end": 2 })), None);
    canvas.ask_again("why", false);
    assert_eq!(canvas.begin_ready("6"), ["why"]);
    assert!(canvas.document("detail").is_none());
    let old = read(&canvas, &json!({ "ids": ["detail"] })).unwrap();
    assert_eq!((&old["rows"][0]["text"], &old["rows"][0]["shown"]), (&json!("A detail"), &json!(false)));
}

#[test]
fn five_hundred_cards_come_in_pages_without_loss() {
    let mut canvas = Canvas::new("Large", "root", None);
    let root = canvas.root_id.clone();
    for number in 0..500 {
        canvas.create(card(&format!("c{number}"), Some(&root), "text", (0., f64::from(number) * 60.)), &format!("{number:03}")).unwrap();
    }
    let pages = pages(&canvas, json!({ "limit": 100 }));
    assert!(pages.iter().all(|rows| rows.iter().map(|row| row.to_string().len()).sum::<usize>() <= PAGE));
    let mut seen: Vec<&str> = pages.iter().flatten().map(|row| row[0].as_str().unwrap()).collect();
    assert_eq!(seen.len(), 501);
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 501);
}

#[test]
fn a_long_text_is_cut_between_letters_and_goes_on() {
    let mut canvas = plan();
    let text = "Größe \"漢字\"\n".repeat(3000);
    canvas.create(card("long", None, &text, (0., 900.)), "9").unwrap();
    let pages = pages(&canvas, json!({ "ids": ["east", "long", "west"] }));
    assert!(pages.len() > 5 && pages.iter().all(|rows| Value::from(rows.clone()).to_string().len() <= PAGE + 200));
    let parts: Vec<&Value> = pages.iter().flatten().filter(|row| row["id"] == "long").collect();
    let whole: String = parts.iter().map(|row| row["text"].as_str().unwrap()).collect();
    assert_eq!(whole, canvas.documents["long"].markdown);
    assert_eq!(parts[1]["from"], parts[0]["text"].as_str().unwrap().len());
    assert_eq!(pages.last().unwrap().last().unwrap()["id"], "west");
}

#[test]
fn a_cursor_is_for_one_state_and_one_question() {
    let mut canvas = plan();
    let first = read(&canvas, &json!({ "limit": 2 })).unwrap();
    let next = json!({ "limit": 3, "cursor": first["cursor"] });
    assert_eq!(ids(&read(&canvas, &next).unwrap()), ["freight", "why", "west"], "the number of rows may change");
    let other = json!({ "view": "branch", "ids": ["east"], "cursor": first["cursor"] });
    assert_eq!(read(&canvas, &other).unwrap_err().code, "stale_cursor");
    // Words of an answer that is still being written change nothing yet.
    canvas.progress("why", "Per", None);
    assert!(read(&canvas, &next).is_ok());
    canvas.update("west", Update { position: Some((1., 1.)), ..Default::default() });
    assert_eq!(read(&canvas, &next).unwrap_err().code, "stale_cursor");
}

#[test]
fn a_canvas_has_the_same_revision_after_it_was_saved() {
    let canvas = plan();
    let again = json_canvas::read(json_canvas::write(&canvas, &canvas.updated_at)).unwrap();
    assert_ne!(again.documents["freight"].position, canvas.documents["freight"].position, "the file gives a docked note a place, for other apps");
    assert_eq!(again.revision(), canvas.revision());
}

#[test]
fn references_are_the_connections_that_name_no_parent() {
    let documents = ["a", "b", "c"].map(|id| json!({ "id": id, "type": "text", "text": id, "x": 0, "y": 0, "width": 10, "height": 10 }));
    let edges = [("1", "a", "b"), ("2", "b", "c"), ("3", "c", "a"), ("4", "a", "b")].map(|(id, from, to)| json!({ "id": id, "fromNode": from, "toNode": to, "label": "see" }));
    let canvas = json_canvas::read(json!({ "nodes": documents.to_vec(), "edges": edges.to_vec() })).unwrap();
    let map = read(&canvas, &json!({})).unwrap();
    assert_eq!(map["links"], json!([["3", "c", "a", "see"], ["4", "a", "b", "see"]]));
    assert_eq!(read(&canvas, &json!({ "ids": ["c"] })).unwrap()["links"], json!([["3", "c", "a", "see"]]));
}

#[test]
fn an_agent_can_read_only_what_has_changed() {
    let mut canvas = plan();
    let known = canvas.revision();
    let since = json!({ "view": "changes", "since": known });
    assert_eq!(read(&canvas, &since).unwrap_err().code, "stale_cursor");
    canvas.remember(&known);
    assert_eq!(read(&canvas, &since).unwrap()["total"], 0);
    canvas.update("west", Update { title: Some("West, cheaper".into()), ..Default::default() });
    canvas.take(&["why".into()]).unwrap();
    let changes = read(&canvas, &since).unwrap();
    assert_eq!((ids(&changes), &changes["gone"]), (vec!["west"], &json!(["why"])));
    assert_eq!(read(&canvas, &json!({ "view": "changes" })).unwrap_err().code, "invalid_action");
}

/// Every answer of a whole read, none of which is larger than its parts may be.
fn answers(canvas: &Canvas, mut args: Value) -> Vec<Value> {
    let mut answers = vec![];
    loop {
        let result = read(canvas, &args).unwrap();
        for name in ["rows", "links", "gone"] {
            assert!(result[name].to_string().len() <= PAGE + 200, "{name} has {} bytes", result[name].to_string().len());
        }
        let cursor = result["cursor"].clone();
        answers.push(result);
        assert!(answers.len() < 500, "the pages come to an end");
        if cursor.is_null() {
            return answers;
        }
        args["cursor"] = cursor;
    }
}

/// All entries of one list in all answers.
fn entries<'a>(answers: &'a [Value], name: &'a str) -> impl Iterator<Item = &'a Value> {
    answers.iter().flat_map(move |answer| answer[name].as_array().into_iter().flatten())
}

#[test]
fn long_words_about_a_card_go_on_like_its_text() {
    let mut canvas = plan();
    let words = ["Größe \"漢字\"\n".repeat(900), "why?\t".repeat(3000), "shorter".to_string()];
    canvas.answer("why", None, Some(&"answer ".repeat(2000)), None);
    let document = std::sync::Arc::make_mut(canvas.documents.get_mut("why").unwrap());
    (document.origin["selected_text"], document.origin["question"], document.origin["instruction"]) = (json!(words[0]), json!(words[1]), json!(words[2]));
    let answers = answers(&canvas, json!({ "ids": ["east", "why", "west"] }));
    let parts: Vec<&Value> = entries(&answers, "rows").filter(|row| row["id"] == "why").collect();
    let whole = |name: &str| parts.iter().filter_map(|row| row[name].as_str()).collect::<String>();
    assert_eq!([whole("on_words"), whole("question"), whole("instruction")], words);
    assert_eq!(whole("text"), canvas.documents["why"].markdown);
    let second = parts.iter().find(|row| row["question_from"].is_u64()).unwrap();
    assert!(words[1][second["question_from"].as_u64().unwrap() as usize..].starts_with(second["question"].as_str().unwrap()));
    assert_eq!(entries(&answers, "rows").last().unwrap()["id"], "west");
}

#[test]
fn many_links_go_on_after_their_rows() {
    let documents = ["a", "b", "c"].map(|id| json!({ "id": id, "type": "text", "text": id, "x": 0, "y": 0, "width": 10, "height": 10 }));
    let edges: Vec<Value> = (0..900).map(|number| json!({ "id": format!("e{number}"), "fromNode": "a", "toNode": "b", "label": "see also" })).collect();
    let canvas = json_canvas::read(json!({ "nodes": documents.to_vec(), "edges": edges })).unwrap();
    let expected: Vec<&Value> = canvas.references().map(|edge| &edge["id"]).collect();
    for args in [json!({}), json!({ "ids": ["a", "c"], "limit": 1 })] {
        let answers = answers(&canvas, args.clone());
        let found: Vec<&Value> = entries(&answers, "links").map(|link| &link[0]).collect();
        assert_eq!(found, expected, "{args}");
        let rows: Vec<&str> = answers.iter().flat_map(ids).collect();
        assert_eq!(rows.len(), answers[0]["total"].as_u64().unwrap() as usize, "no row comes twice: {args}");
    }
}

#[test]
fn many_removed_cards_come_in_pages() {
    let mut canvas = plan();
    let root = canvas.root_id.clone();
    let removed: Vec<String> = (0..900).map(|number| format!("removed-card-{number:04}")).collect();
    for id in &removed {
        canvas.create(card(id, Some(&root), "text", (0., 0.)), "7").unwrap();
    }
    let known = canvas.revision();
    canvas.remember(&known);
    canvas.take(&removed).unwrap();
    canvas.update("west", Update { title: Some("West, cheaper".into()), ..Default::default() });
    let answers = answers(&canvas, json!({ "view": "changes", "since": known }));
    let mut gone: Vec<&str> = entries(&answers, "gone").map(|id| id.as_str().unwrap()).collect();
    gone.sort();
    assert_eq!(gone, removed);
    assert_eq!(answers.iter().flat_map(ids).collect::<Vec<_>>(), ["west"]);
}

#[test]
fn a_version_is_not_a_row_of_a_map() {
    let mut canvas = plan();
    canvas.remember("known");
    let version = version(&canvas.documents["east"]);
    for view in ["map", "near", "changes"] {
        let args = json!({ "view": view, "ids": ["east"], "since": "known", "version": version });
        assert_eq!(read(&canvas, &args).map_err(|refusal| refusal.code), Err("invalid_action"), "{view}");
    }
}

#[test]
fn a_file_is_reached_only_through_a_card_that_shows_it() {
    let mut canvas = plan();
    let markdown = "Prices rise. ![](asset:chart.png) First page\nSecond page";
    canvas.create(card("report", None, markdown, (0., 900.)), "9").unwrap();
    let markdown = canvas.documents["report"].markdown.clone();
    let line = |page: u64, words: &str| { let start = markdown.find(words).unwrap(); json!({ "p": page, "s": start, "e": start + words.len() }) };
    let pages = json!([{ "n": 1, "view": [0, 0, 9, 9] }, { "n": 2, "view": [0, 0, 9, 9] }]);
    canvas.set_extension("report", "pdf", json!({ "version": 2, "source": { "asset": "a.pdf" }, "pages": pages, "lines": [line(1, "First page"), line(2, "Second page")] }));
    let file = |args: Value| asset(&canvas, &args);
    let image = file(json!({ "id": "report", "name": "chart.png" })).unwrap();
    assert_eq!((&image["media_type"], image.get("page")), (&json!("image/png"), None));
    let page = file(json!({ "id": "report", "name": "a.pdf", "page": 2 })).unwrap();
    assert_eq!((&page["text"], &page["pages"], &page["draw"]["n"]), (&json!("Second page"), &json!(2), &json!(2)));
    assert_eq!(file(json!({ "id": "report", "name": "a.pdf" })).unwrap()["text"], "First page");
    for args in [json!({ "id": "report", "name": "a.pdf", "page": 3 }), json!({ "id": "east", "name": "chart.png" }), json!({ "id": "report", "name": "../secret.png" }), json!({ "id": "north", "name": "chart.png" })] {
        assert_eq!(file(args).unwrap_err().code, "missing_source");
    }
    canvas.set_extension("report", "pdf", json!({ "converted": true, "source": { "asset": "a.pdf" }, "pages": pages, "lines": [line(1, "First page")] }));
    assert!(asset(&canvas, &json!({ "id": "report", "name": "a.pdf" })).unwrap().get("text").is_none());
}
