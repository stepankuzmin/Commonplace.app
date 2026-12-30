//! What an agent changes in the open book, and how the person takes it back.

use super::{
    versions::{Agent, open_book, tree},
    *,
};

/// Changes the open book as an agent does, and returns what the agent hears.
fn change(agent: &mut Agent, canvas: &Entity<Canvas>, operation: &str, actions: Value, cx: &mut VisualTestContext) -> Value {
    let (book, revision) = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().map(|book| (book.id.clone(), book.revision())).unwrap());
    let sent = json!({ "book": book, "revision": revision, "operation_id": operation, "actions": actions });
    agent.call("change", json!({ "sent": sent, "by": "Claude Code" }), cx);
    agent.heard.try_iter().map(|said| said["value"].clone()).last().unwrap()
}

/// The canvas shows exactly what is in the document.
fn assert_shown(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    canvas.read_with(cx, |canvas, _| {
        let book = canvas.book.as_ref().unwrap();
        assert_eq!(canvas.cards.len(), book.nodes.len());
        for card in &canvas.cards {
            let node = book.node(&card.id).unwrap();
            assert_eq!((card.x, card.y, card.is_collapsed, &card.parent, card.is_docked), (node.position.0 as f32, node.position.1 as f32, node.collapsed, &node.parent_id, node.is_docked()));
            assert_eq!(canvas.order.iter().filter(|shown| canvas.cards[**shown].id == card.id).count(), usize::from(!card.is_docked));
        }
    });
}

#[gpui::test]
fn the_window_shows_what_an_agent_changed_and_undo_takes_it_back(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    let places = |cx: &mut VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes.values().map(|node| (node.id.clone(), node.position, node.collapsed, node.origin.clone())).collect::<Vec<_>>());
    let before = places(cx);
    let result = change(&mut agent, &canvas, "o1", json!([
        { "op": "add", "text": "Both dig.", "title": "Together", "alias": "t", "box": { "x": 100, "y": 900, "width": 300, "height": 200 } },
        { "op": "add", "kind": "note", "text": "Look here", "parent": "a", "dock": true, "quote": "rabbits" },
        { "op": "link", "source": "t", "target": "b" },
        { "op": "move", "id": "b", "dx": 40, "dy": 30, "scope": "branch" },
        { "op": "fold", "id": "d", "closed": true },
    ]), cx);
    assert_eq!(result["status"], "saved");
    assert_shown(&canvas, cx);
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.toasts.iter().any(|toast| toast.says("Claude Code added a card, added a note, added a connection, arranged a card, folded a card.")));
        let note = canvas.index_of(result["added"][1].as_str().unwrap()).unwrap();
        assert!(canvas.cards[note].anchor.is_some(), "the words of the note were found");
        assert!(canvas.saver.flush().is_none());
    });
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    cx.run_until_parked();
    assert_shown(&canvas, cx);
    assert_eq!(places(cx), before);
}

#[gpui::test]
fn undo_says_when_the_person_has_gone_on(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    change(&mut agent, &canvas, "o1", json!([{ "op": "move", "id": "c", "dx": 5, "dy": 5 }]), cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.book.as_mut().unwrap().update("c", Update { position: Some((9., 9.)), ..Default::default() });
        canvas.press_toast(window, cx);
        assert!(canvas.toasts.iter().any(|toast| toast.starts_with("Card c has changed since.")));
        assert_eq!(canvas.book.as_ref().unwrap().nodes["c"].position, (9., 9.));
    });
}

#[gpui::test]
fn an_agent_does_not_touch_a_card_that_the_person_renames(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.rename(canvas.index_of("c").unwrap(), window, cx));
    let result = change(&mut agent, &canvas, "o1", json!([{ "op": "move", "id": "b", "dx": 5, "dy": 5, "scope": "branch" }]), cx);
    assert_eq!(result["error"], "busy");
    assert_eq!(change(&mut agent, &canvas, "o2", json!([{ "op": "move", "id": "b", "dx": 5, "dy": 5 }]), cx)["status"], "saved");
}

#[gpui::test]
fn a_removed_branch_can_still_come_back_after_a_change(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("d").unwrap(), window, cx));
    change(&mut agent, &canvas, "o1", json!([{ "op": "move", "id": "c", "dx": 5, "dy": 5 }]), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    cx.run_until_parked();
    assert_shown(&canvas, cx);
    assert!(canvas.read_with(cx, |canvas, _| canvas.index_of("d").is_some()));
}
