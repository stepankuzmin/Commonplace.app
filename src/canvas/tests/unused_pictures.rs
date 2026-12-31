//! When a picture leaves the canvas with the last text that shows it, and when something can still bring it back.

use super::*;
use crate::book::{change::change, versions::Field};

const A: &str = "Look: ![](asset:a.png)";

/// Shows the example with pictures `a.png` and `b.png`. Its docked note shows the first one.
fn open_with_pictures(cx: &mut TestAppContext) -> (Entity<CanvasView>, &mut VisualTestContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update(cx, |canvas_view, cx| {
        let id = canvas_view.canvas.as_ref().unwrap().id.clone();
        ["a.png", "b.png"].iter().for_each(|name| canvas_view.store.put_asset(&id, name, b"x").unwrap());
        write("docked", A, canvas_view, cx);
    });
    (canvas_view, cx)
}

fn write(note: &str, text: &str, canvas_view: &mut CanvasView, cx: &mut Context<CanvasView>) {
    canvas_view.write_note(canvas_view.index_of(note).unwrap(), text, cx);
}

fn files(canvas_view: &CanvasView) -> Vec<String> {
    canvas_view.store.files(&canvas_view.canvas.as_ref().unwrap().id).unwrap().into_keys().collect()
}

#[gpui::test]
fn a_picture_leaves_the_canvas_and_its_file_with_the_last_note_that_shows_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_with_pictures(cx);
    give_file(&canvas_view, cx);
    let file = store_of(&canvas_view, cx).folder().join("own.canvas");
    assert!(std::fs::read_to_string(&file).unwrap().contains("a.png"));
    canvas_view.update(cx, |canvas_view, cx| {
        write("placed", A, canvas_view, cx);
        write("docked", "Nothing to see.", canvas_view, cx);
        assert_eq!(files(canvas_view), ["a.png", "b.png"], "another note shows it");
        write("placed", "![](asset:b.png)", canvas_view, cx);
        assert_eq!(files(canvas_view), ["b.png"]);
        canvas_view.save();
        assert!(canvas_view.saver.flush().is_none());
    });
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains("a.png") && saved.contains("b.png"));
}

#[gpui::test]
fn a_picture_leaves_the_canvas_with_an_edit_of_a_document_but_not_of_an_answer(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_with_pictures(cx);
    canvas_view.update(cx, |canvas_view, cx| {
        write("docked", "Words", canvas_view, cx);
        let id = canvas_view.canvas.as_ref().unwrap().id.clone();
        canvas_view.store.replace_asset(&id, "a.png", b"x").unwrap();
        // No question led to this one, so it has no versions.
        canvas_view.keep_answer("answer", A, cx);
        canvas_view.keep_answer("answer", "Words", cx);
        assert_eq!(files(canvas_view), ["b.png"]);
        let canvas = canvas_view.canvas.as_mut().unwrap();
        canvas.ask(crate::book::Ask { document_id: "q".into(), question: "Why?".into(), ..Default::default() }, "now").unwrap();
        canvas.answer("q", None, Some("![](asset:b.png)"), None);
        canvas_view.add_card("q", cx);
        canvas_view.keep_answer("q", "Words", cx);
        assert_eq!(files(canvas_view), ["b.png"], "the version before shows it");
    });
}

#[gpui::test]
fn a_picture_stays_while_a_removed_branch_can_come_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_with_pictures(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        write("placed", A, canvas_view, cx);
        canvas_view.remove_branch(canvas_view.index_of("answer").unwrap(), window, cx);
        write("placed", "Words", canvas_view, cx);
        assert_eq!(files(canvas_view), ["a.png", "b.png"]);
        canvas_view.undo(window, cx);
        assert!(canvas_view.canvas.as_ref().unwrap().document("docked").unwrap().markdown == A && canvas_view.removal.is_none());
    });
}

#[gpui::test]
fn a_picture_stays_while_words_or_a_change_can_bring_it_back(cx: &mut TestAppContext) {
    type Keep = fn(&mut CanvasView, &mut Context<CanvasView>);
    let keeps: [(&str, Keep); 5] = [
        ("a change of an agent that can be undone", |canvas_view, _| {
            let canvas = canvas_view.canvas.as_mut().unwrap();
            let args = json!({ "revision": canvas.revision(), "operation_id": "o", "actions": [{ "op": "edit", "id": "docked", "text": format!("{A} indeed") }] });
            change(canvas, &args, "Codex", "2").unwrap();
            canvas.approve("o", "3").unwrap();
        }),
        ("a change of an agent that waits", |canvas_view, _| {
            let canvas = canvas_view.canvas.as_mut().unwrap();
            let args = json!({ "revision": canvas.revision(), "operation_id": "o", "actions": [{ "op": "edit", "id": "docked", "text": "Now\nasset:a.png" }] });
            assert_eq!(change(canvas, &args, "Codex", "2").unwrap()["status"], "needs_confirmation");
        }),
        ("words that were not sent", |canvas_view, _| assert!(canvas_view.canvas.as_mut().unwrap().set_unsent(Field::Below("answer"), A))),
        ("a copy of the note", |canvas_view, cx| canvas_view.copy_document("docked", false, cx)),
        ("a note that is a question now", |canvas_view, _| {
            let note = canvas_view.canvas.as_ref().unwrap().document("docked").unwrap().clone();
            canvas_view.conversions.insert("other".into(), note);
        }),
    ];
    for (what, keep) in keeps {
        let (canvas_view, cx) = open_with_pictures(cx);
        canvas_view.update(cx, |canvas_view, cx| {
            keep(canvas_view, cx);
            write("docked", "Words", canvas_view, cx);
            assert_eq!(files(canvas_view), ["a.png", "b.png"], "{what}");
            cx.set_global(crate::composer::Copied::default());
        });
    }
}

#[gpui::test]
fn a_picture_that_was_cut_out_of_a_note_can_go_into_another_one(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_with_pictures(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        write("placed", A, canvas_view, cx);
        write("docked", "Words", canvas_view, cx);
        canvas_view.write_on_card(canvas_view.index_of("placed").unwrap(), window, cx);
    });
    cx.simulate_keystrokes("cmd-a cmd-x");
    cx.simulate_input("Nothing");
    cx.simulate_keystrokes("enter");
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.canvas.as_ref().unwrap().document("placed").unwrap().markdown, "Nothing"));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_note(point(px(300.), px(700.)), window, cx));
    cx.simulate_keystrokes("cmd-v enter");
    canvas_view.read_with(cx, |canvas_view, _| {
        assert_eq!(canvas_view.canvas.as_ref().unwrap().documents.values().last().unwrap().markdown, A);
        assert_eq!(files(canvas_view), ["a.png", "b.png"]);
    });
}

#[gpui::test]
fn a_picture_stays_while_an_open_field_shows_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_with_pictures(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_note(point(px(300.), px(700.)), window, cx));
    cx.simulate_input(A);
    canvas_view.update(cx, |canvas_view, cx| {
        write("docked", "Words", canvas_view, cx);
        assert_eq!(files(canvas_view), ["a.png", "b.png"]);
    });
}
