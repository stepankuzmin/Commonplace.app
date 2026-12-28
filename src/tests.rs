//! Uses the whole window the way a person does, with a pretend screen, clipboard and file dialogs.

use crate::{
    actions,
    document::{Document, new_id},
    mindmap::MindMap,
    settings::{self, Settings},
};
use gpui::{Entity, Focusable, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext, point, px};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

struct Desk {
    folder: PathBuf,
    map: Entity<MindMap>,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn start(cx: &mut TestAppContext) -> (Desk, &mut VisualTestContext) {
    let folder = std::env::temp_dir().join(new_id());
    std::fs::create_dir(&folder).unwrap();
    cx.update(|cx| {
        cx.set_global(Settings::load(&folder.join("App")));
        settings::apply_theme(cx.window_appearance(), cx);
        actions::install(cx);
    });
    let (map, cx) = cx.add_window_view(MindMap::new);
    cx.simulate_resize(gpui::size(px(1024.), px(728.)));
    map.update_in(cx, |map, window, cx| window.focus(&map.welcome.focus_handle(cx), cx));
    (Desk { folder, map }, cx)
}

impl Desk {
    fn open(&self, canvas: Value, cx: &mut VisualTestContext) -> PathBuf {
        let file = self.folder.join("test.canvas");
        std::fs::write(&file, canvas.to_string()).unwrap();
        assert!(self.map.update_in(cx, |map, window, cx| map.open(&file, window, cx)));
        cx.run_until_parked();
        file
    }
    fn wait(&self, cx: &mut VisualTestContext, ms: u64) {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    }
}

fn family() -> Value {
    json!({"nodes": [
        {"id": "a", "type": "text", "x": 0, "y": 0, "width": 400, "height": 300, "text": "# Parent\n\nSome words here."},
        {"id": "b", "type": "text", "x": 460, "y": 0, "width": 400, "height": 300, "text": "Child"},
        {"id": "c", "type": "text", "x": 920, "y": 0, "width": 400, "height": 300, "text": "Grandchild"}],
      "edges": [{"id": "1", "fromNode": "a", "toNode": "b"}, {"id": "2", "fromNode": "b", "toNode": "c"}]})
}

fn copied(cx: &VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui::test]
fn copying_cards_and_text(cx: &mut TestAppContext) {
    let (desk, cx) = start(cx);
    desk.open(family(), cx);
    cx.dispatch_action(actions::CopyDocument);
    assert_eq!(copied(cx).unwrap(), "# Parent\n\nSome words here.");
    cx.simulate_keystrokes("cmd-] cmd-]");
    cx.dispatch_action(actions::CopyTrail);
    assert_eq!(copied(cx).unwrap(), "# Parent\n\nSome words here.\n\n---\n\nChild\n\n---\n\nGrandchild");
    cx.simulate_keystrokes("cmd-[ cmd-[ cmd-a cmd-c");
    assert_eq!(copied(cx).unwrap(), "Parent\nSome words here.");
    // The clipboard becomes a new card.
    cx.dispatch_action(actions::ImportClipboard);
    desk.map.read_with(cx, |map, _| assert_eq!(map.focused_card().unwrap().raw(), "Parent\nSome words here."));
}

#[gpui::test]
fn editing_with_the_keyboard(cx: &mut TestAppContext) {
    let (desk, cx) = start(cx);
    let file = desk.open(family(), cx);
    let text = |cx: &mut VisualTestContext| desk.map.read_with(cx, |map, _| map.focused_card().unwrap().raw().to_string());
    cx.simulate_keystrokes("cmd-] enter cmd-a");
    cx.simulate_input("One two three");
    cx.simulate_keystrokes("alt-backspace enter");
    cx.simulate_input("next");
    assert_eq!(text(cx), "One two \nnext");
    cx.simulate_keystrokes("cmd-left backspace shift-left shift-left shift-left cmd-x cmd-up cmd-v");
    assert_eq!(text(cx), "wo One tnext");
    cx.simulate_keystrokes("cmd-z cmd-z cmd-z");
    assert_eq!(text(cx), "One two \nnext");
    cx.simulate_keystrokes("cmd-shift-z escape");
    assert_eq!(text(cx), "One two next");
    // Once the edit is finished, it is one step.
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(cx), "Child");
    cx.simulate_keystrokes("cmd-shift-z");
    desk.wait(cx, 500);
    let saved = Document::parse(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(saved.nodes[1]["text"], "One two next");
}

#[gpui::test]
fn branches_fold_after_a_while_and_come_back(cx: &mut TestAppContext) {
    let (desk, cx) = start(cx);
    desk.open(family(), cx);
    cx.update(|_, cx| cx.global_mut::<Settings>().set("autoTidy", true).unwrap());
    let hidden = |cx: &mut VisualTestContext| desk.map.read_with(cx, |map, _| map.cards.iter().map(|card| card.hidden).collect::<Vec<_>>());
    desk.map.update_in(cx, |map, window, cx| {
        map.tidy(window, cx);
        // As if nobody had looked for three minutes.
        map.cards.iter_mut().for_each(|card| card.last_viewed = card.last_viewed.checked_sub(Duration::from_secs(180)).unwrap());
        map.tidy(window, cx);
    });
    assert_eq!(hidden(cx), [false, true, true]);
    cx.simulate_keystrokes("cmd-]");
    assert_eq!(hidden(cx), [false, false, true], "looking at a branch shows it");
    cx.dispatch_action(actions::ShowAllBranches);
    assert_eq!(hidden(cx), [false, false, false]);
}

#[gpui::test]
fn saving_a_canvas_elsewhere_and_starting_a_new_one(cx: &mut TestAppContext) {
    let (desk, cx) = start(cx);
    // Something typed on an empty canvas is kept in a draft at once.
    cx.simulate_keystrokes("cmd-n");
    cx.simulate_input("Draft");
    desk.wait(cx, 500);
    let draft = desk.folder.join("App/Untitled.canvas");
    assert_eq!(Document::parse(&std::fs::read(&draft).unwrap()).unwrap().nodes[0]["text"], "Draft");
    // The dialog does not add the extension, so the app does.
    let folder = desk.folder.clone();
    cx.simulate_keystrokes("cmd-s");
    cx.simulate_new_path_selection(|_| Some(folder.join("mine")));
    cx.run_until_parked();
    assert!(folder.join("mine.canvas").exists());
    cx.simulate_keystrokes("cmd-shift-n");
    cx.simulate_new_path_selection(|_| Some(folder.join("fresh.canvas")));
    cx.run_until_parked();
    desk.map.read_with(cx, |map, _| {
        assert_eq!((map.files.file.clone(), map.cards.len()), (Some(folder.join("fresh.canvas")), 0));
    });
    // A name whose completed form already exists is not replaced without asking.
    cx.simulate_keystrokes("cmd-shift-s");
    cx.simulate_new_path_selection(|_| Some(folder.join("mine")));
    cx.run_until_parked();
    desk.map.read_with(cx, |map, _| assert!(map.status.as_ref().unwrap().contains("already exists")));
    assert_eq!(Document::parse(&std::fs::read(folder.join("mine.canvas")).unwrap()).unwrap().nodes.len(), 1);
}

#[gpui::test]
fn exporting_the_canvas_as_a_page(cx: &mut TestAppContext) {
    let (desk, cx) = start(cx);
    desk.open(family(), cx);
    let page = desk.folder.join("page.html");
    cx.dispatch_action(actions::ExportHtml);
    cx.simulate_new_path_selection(|_| Some(page.clone()));
    cx.run_until_parked();
    let html = std::fs::read_to_string(page).unwrap();
    assert!(html.contains("<title>Parent</title>") && html.contains(r##"<a href="#b">Child</a>"##));
}

#[gpui::test]
fn asking_about_a_passage_while_reading(cx: &mut TestAppContext) {
    let (desk, cx) = start(cx);
    desk.open(family(), cx);
    let before = desk.map.read_with(cx, |map, _| map.view);
    cx.simulate_keystrokes("ctrl-cmd-r");
    let words = desk.map.read_with(cx, |map, _| map.reading.as_ref().unwrap().area.origin) + point(px(40.), px(60.));
    for click_count in [1, 2] {
        let (button, position, modifiers) = (MouseButton::Left, words, Modifiers::default());
        cx.simulate_event(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false });
        cx.simulate_event(MouseUpEvent { button, position, modifiers, click_count });
    }
    let quote = desk.map.read_with(cx, |map, _| map.owner_quote().to_string());
    assert!(["Some", "words"].contains(&quote.as_str()), "{quote:?}");
    // A branch of the document has its own question. Going back leaves the canvas where it was.
    cx.simulate_keystrokes("cmd-]");
    desk.map.read_with(cx, |map, _| assert!(map.owner == map.focused && map.owner_quote().is_empty() && map.reading.is_some()));
    cx.simulate_keystrokes("escape");
    desk.map.read_with(cx, |map, _| {
        assert!(map.reading.is_none() && map.owner.is_none());
        assert_eq!((map.view, map.focused_card().unwrap().raw()), (before, "Child"));
    });
}

#[gpui::test]
fn resizing_a_card_by_its_corner_is_one_step(cx: &mut TestAppContext) {
    let (desk, cx) = start(cx);
    desk.open(family(), cx);
    let (corner, scale) = desk.map.read_with(cx, |map, _| (map.window_point(395., 295.), map.view.scale));
    cx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::default());
    for step in [1., 2.] {
        let to = corner + point(px(30. * scale * step), px(-100. * scale * step));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    }
    cx.simulate_mouse_up(corner, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let size = |cx: &mut VisualTestContext| desk.map.read_with(cx, |map, _| (map.cards[0].data["width"].clone(), map.cards[0].data["height"].clone()));
    assert_eq!(size(cx), (json!(460), json!(160)), "the height stops at its minimum");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(size(cx), (json!(400), json!(300)));
}

#[gpui::test]
fn a_link_is_selected_by_clicking_near_it(cx: &mut TestAppContext) {
    let (desk, cx) = start(cx);
    desk.open(family(), cx);
    let middle = desk.map.read_with(cx, |map, _| map.window_point(430., 150.)) + point(px(0.), px(3.));
    cx.simulate_click(middle, Modifiers::default());
    desk.map.read_with(cx, |map, _| assert_eq!((map.selected_link, map.focused.clone()), (Some(0), None)));
    cx.simulate_keystrokes("backspace");
    desk.map.read_with(cx, |map, _| assert_eq!((map.edges.len(), map.cards.len()), (1, 3)));
    cx.simulate_keystrokes("cmd-z");
    desk.map.read_with(cx, |map, _| assert_eq!(map.edges.len(), 2));
}

#[test]
fn file_addresses_become_paths() {
    assert_eq!(crate::file_from("file:///a%20b/%D0%AE.canvas").unwrap().to_str().unwrap(), "/a b/Ю.canvas");
    assert_eq!(crate::file_from("https://x"), None);
}
