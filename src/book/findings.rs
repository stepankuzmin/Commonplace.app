//! Findings: what a card and its branch taught, brought back into the card above. A finding is a note in the margin of that card. It
//! keeps the versions it was made from, so everybody can see when one of them is not the same any more.

use super::{Book, Node, read::version};
use serde_json::{Value, json};
use std::collections::HashSet;

const FINDING: &str = "finding";

/// A card that a finding was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub id: String,
    pub title: String,
    /// Whether the card is gone, says something else now, or has a finding that is outdated itself.
    pub is_outdated: bool,
}

impl Node {
    pub fn is_finding(&self) -> bool {
        self.extension(FINDING)["sources"].is_array()
    }
}

impl Book {
    /// Writes down what a finding was made from. `waiting` are the questions that had no answer then, which it does not miss.
    pub(super) fn set_sources(&mut self, finding: &str, sources: &[String], branch: Option<&str>, waiting: &[String]) {
        let sources: Vec<Value> = sources.iter().filter_map(|id| self.node(id)).map(|node| json!({ "id": node.id, "version": version(node), "title": node.title })).collect();
        self.set_extension(finding, FINDING, json!({ "sources": sources, "branch": branch, "waiting": waiting }));
    }

    /// The cards that a finding was made from, as they are now.
    pub fn sources(&self, finding: &str) -> Vec<Source> {
        self.sources_of(finding, &mut HashSet::new())
    }

    fn sources_of(&self, finding: &str, seen: &mut HashSet<String>) -> Vec<Source> {
        let Some(node) = self.node(finding) else { return vec![] };
        // Connections may go around in a circle, but no finding can wait for itself.
        if !seen.insert(finding.to_string()) {
            return vec![];
        }
        let known = node.extension(FINDING);
        let text = |source: &Value, name: &str| source[name].as_str().unwrap_or_default().to_string();
        let mut sources: Vec<Source> = vec![];
        for source in known["sources"].as_array().into_iter().flatten() {
            let id = text(source, "id");
            let now = self.node(&id);
            let mut is_outdated = now.is_none_or(|now| version(now) != text(source, "version"));
            for below in self.children(&id).filter(|child| child.is_finding() && child.id != finding) {
                is_outdated |= self.sources_of(&below.id, seen).iter().any(|source| source.is_outdated);
            }
            sources.push(Source { title: now.map_or_else(|| text(source, "title"), |now| now.title.clone()), id, is_outdated });
        }
        // Moving a document into or out of a branch changes what the finding covers.
        if let Some(branch) = known["branch"].as_str().filter(|branch| self.node(branch).is_some()) {
            let members = self.subtree(branch);
            let mut current: HashSet<_> = members.iter().collect();
            for source in &mut sources {
                source.is_outdated |= !current.remove(&source.id);
            }
            for id in members.iter().filter(|id| current.contains(id) && id.as_str() != finding && !self.was_waiting(finding, id)) {
                sources.push(Source { title: self.nodes[id].title.clone(), id: id.clone(), is_outdated: true });
            }
        }
        sources
    }

    /// Whether a question had no answer when the finding was made.
    pub(super) fn was_waiting(&self, finding: &str, id: &str) -> bool {
        self.node(finding).is_some_and(|node| node.extension(FINDING)["waiting"].as_array().is_some_and(|waiting| waiting.iter().any(|known| known == id)))
    }

    /// Whether something that a finding rests on is not as it was.
    pub fn is_outdated(&self, finding: &str) -> bool {
        self.sources(finding).iter().any(|source| source.is_outdated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{New, Update, change::change, json_canvas, tools};

    /// A plan with two bids, and a note about freight below one of them.
    fn plan() -> Book {
        let mut book = Book::new("Plan", "Choose a bid.", None);
        let root = book.root_id.clone();
        for (id, parent) in [("east", root.as_str()), ("west", root.as_str()), ("freight", "east"), ("ton", "freight")] {
            book.create(New { id: id.into(), parent_id: Some(parent.into()), title: Some(id.into()), markdown: format!("The {id} text."), position: (600., 0.), ..Default::default() }, id).unwrap();
        }
        book
    }

    fn compact(book: &mut Book, operation: &str, target: &str, sources: &[&str], scope: &str) -> Value {
        let args = json!({ "book": book.id, "revision": book.revision(), "operation_id": operation, "target": target, "sources": sources, "scope": scope, "text": "East is cheaper if freight costs less than 7." });
        assert_eq!(tools::check("compact", &args), Some(Ok(())));
        change(book, &tools::as_change("compact", &args), "Codex", "now").unwrap_or_else(|refusal| refusal.write())
    }

    fn finding_on(book: &Book, id: &str) -> String {
        book.children(id).find(|child| child.is_finding()).unwrap().id.clone()
    }

    #[test]
    fn a_finding_waits_for_the_person_and_keeps_its_sources() {
        let mut book = plan();
        let root = book.root_id.clone();
        assert_eq!(compact(&mut book, "o1", &root, &["east", "freight"], "selected")["status"], "needs_confirmation");
        let steps = book.preview("o1").unwrap();
        assert_eq!((steps[0].title.as_str(), steps[0].after.as_str()), ("Bring back into “Plan”", "East is cheaper if freight costs less than 7."));
        assert_eq!((steps[1].title.as_str(), steps[1].after.as_str()), ("Made from", "“east”, “freight”"));
        assert_eq!((steps[2].title.as_str(), steps[2].after.as_str()), ("Not included", "“ton”"));
        let before = book.nodes[&root].clone();
        book.approve("o1", "now").unwrap();
        let book = json_canvas::read(json_canvas::write(&book, &book.updated_at)).unwrap();
        let finding = finding_on(&book, &root);
        assert_eq!(book.nodes[&root].markdown, before.markdown, "the card itself stays as it was");
        assert!(book.nodes[&finding].is_docked() && !book.is_outdated(&finding));
        assert_eq!(book.sources(&finding).iter().map(|source| source.id.as_str()).collect::<Vec<_>>(), ["east", "freight"]);
        let mut book = book;
        let edit = json!({ "book": book.id, "revision": book.revision(), "operation_id": "o2", "actions": [{ "op": "edit", "id": finding, "text": "x" }] });
        assert_eq!(change(&mut book, &edit, "Codex", "now").unwrap()["status"], "needs_confirmation", "what the person confirmed is theirs");
    }

    #[test]
    fn the_person_can_change_the_words_before_they_apply() {
        let mut book = plan();
        let root = book.root_id.clone();
        let args = json!({ "book": book.id, "revision": book.revision(), "operation_id": "o1", "target": root, "sources": ["east"], "text": "East is cheaper." });
        let sent = tools::as_change("compact", &args);
        change(&mut book, &sent, "Codex", "now").unwrap();
        book.edit_proposed_finding("o1", " East is cheaper before freight. ");
        book.edit_proposed_finding("o1", " ");
        let mut book = json_canvas::read(json_canvas::write(&book, &book.updated_at)).unwrap();
        assert_eq!((book.proposed_finding("o1").as_deref(), book.preview("o1").unwrap()[0].after.as_str()), (Some("East is cheaper before freight."), "East is cheaper before freight."));
        assert_eq!(change(&mut book, &sent, "Codex", "now").unwrap()["status"], "needs_confirmation", "the agent's call is still the same one");
        book.approve("o1", "now").unwrap();
        assert_eq!(book.nodes[&finding_on(&book, &root)].markdown, "East is cheaper before freight.");
        assert_eq!(change(&mut book, &sent, "Codex", "now").unwrap()["status"], "saved");
        assert_eq!(book.proposed_finding("o1"), None);
    }

    #[test]
    fn the_question_that_asked_for_a_finding_is_no_part_of_it() {
        let mut book = plan();
        let root = book.root_id.clone();
        let ask = crate::book::Ask { node_id: "please".into(), parent_id: Some("freight".into()), question: "Bring this back".into(), is_followup: true, ..Default::default() };
        book.ask(ask, "9").unwrap();
        compact(&mut book, "o1", &root, &["east"], "branch");
        // Its answer arrives while the person reads the suggestion.
        book.answer("please", None, Some("I suggested a finding."), None);
        assert_eq!(book.preview("o1").unwrap().iter().map(|step| step.title.as_str()).collect::<Vec<_>>(), ["Bring back into “Plan”", "Made from"]);
        book.approve("o1", "now").unwrap();
        let finding = finding_on(&book, &root);
        assert_eq!(book.sources(&finding).iter().map(|source| source.id.as_str()).collect::<Vec<_>>(), ["east", "freight", "ton"]);
        assert!(!book.is_outdated(&finding));
    }

    #[test]
    fn a_finding_can_be_suggested_and_applied_while_its_question_is_being_answered() {
        let mut book = plan();
        let root = book.root_id.clone();
        let ask = crate::book::Ask { node_id: "please".into(), parent_id: Some("east".into()), question: "Bring this back".into(), is_followup: true, ..Default::default() };
        book.ask(ask, "9").unwrap();
        book.live.answering.insert("please".into());
        assert_eq!(compact(&mut book, "o1", &root, &["east"], "branch")["status"], "needs_confirmation");
        book.approve_and_fold("o1", "now").unwrap();
        assert!(book.node(&finding_on(&book, &root)).is_some() && book.nodes["please"].is_pending);
    }

    #[test]
    fn only_its_own_branch_matters_to_a_finding_that_waits() {
        let mut book = plan();
        let root = book.root_id.clone();
        compact(&mut book, "o1", &root, &["east"], "branch");
        let mut other = book.clone();
        // Another branch below the same card moves and grows while the person reads.
        book.update("west", Update { position: Some((5., 5.)), ..Default::default() });
        book.create(New { id: "rhine".into(), parent_id: Some(root.clone()), markdown: "1,230 km".into(), ..Default::default() }, "9").unwrap();
        assert!(book.approve("o1", "now").is_ok());
        other.create(New { id: "new".into(), parent_id: Some("freight".into()), markdown: "It is 9 now".into(), ..Default::default() }, "9").unwrap();
        assert_eq!(other.approve("o1", "now").unwrap_err().code, "conflict");
    }

    #[test]
    fn only_a_connected_part_of_the_branch_can_be_brought_back() {
        let mut book = plan();
        let root = book.root_id.clone();
        for (target, sources, scope) in [("east", vec!["west"], "selected"), (root.as_str(), vec!["freight"], "selected"), (&root, vec!["east", "ton"], "selected"), (&root, vec!["east", "west"], "branch"), (&root, vec!["east", "east"], "selected"), ("east", vec!["east"], "selected")] {
            assert_eq!(compact(&mut book, "o1", target, &sources, scope)["error"], "invalid_action", "{sources:?} into {target}");
        }
        assert!(book.proposals().is_empty());
    }

    #[test]
    fn a_changed_source_makes_every_finding_above_it_outdated() {
        let mut book = plan();
        let root = book.root_id.clone();
        for (operation, target, source) in [("o1", "east", "freight"), ("o2", root.as_str(), "east")] {
            compact(&mut book, operation, target, &[source], "branch");
            book.approve(operation, "now").unwrap();
        }
        let (lower, upper) = (finding_on(&book, "east"), finding_on(&book, &root));
        let is_outdated = |book: &Book| (book.is_outdated(&lower), book.is_outdated(&upper));
        assert_eq!(is_outdated(&book), (false, false));
        book.update("ton", Update { position: Some((5., 5.)), collapsed: Some(true), ..Default::default() });
        assert_eq!(is_outdated(&book), (false, false), "a place says nothing");
        let mut more = book.clone();
        more.create(New { id: "new".into(), parent_id: Some("freight".into()), markdown: "New".into(), ..Default::default() }, "9").unwrap();
        assert_eq!(is_outdated(&more), (true, true), "a new card in the branch is not in the findings");
        let mut gone = book.clone();
        gone.take(&["ton".into()]).unwrap();
        assert_eq!(is_outdated(&gone), (true, true));
        book.update("ton", Update { title: Some("Per ton".into()), ..Default::default() });
        assert_eq!(is_outdated(&book), (true, true));
        assert_eq!(book.sources(&lower).iter().find(|source| source.is_outdated).unwrap().title, "Per ton");
    }

    #[test]
    fn a_document_moved_out_of_the_branch_makes_its_finding_outdated() {
        let mut book = plan();
        let root = book.root_id.clone();
        compact(&mut book, "summary", &root, &["east"], "branch");
        book.approve("summary", "now").unwrap();
        let finding = finding_on(&book, &root);
        let args = json!({ "book": book.id, "revision": book.revision(), "operation_id": "move",
            "actions": [{ "op": "reparent", "id": "ton", "parent": "west" }] });
        assert_eq!(change(&mut book, &args, "Codex", "now").unwrap()["status"], "needs_confirmation");
        book.approve("move", "now").unwrap();
        assert!(book.sources(&finding).iter().any(|source| source.id == "ton" && source.is_outdated));
        book.undo_for_person("move").unwrap();
        assert!(!book.is_outdated(&finding));
    }

    #[test]
    fn a_finding_that_rests_on_an_outdated_one_is_outdated_too() {
        let mut book = plan();
        let root = book.root_id.clone();
        for (operation, target, source) in [("o1", "freight", "ton"), ("o2", root.as_str(), "east")] {
            compact(&mut book, operation, target, &[source], "selected");
            book.approve(operation, "now").unwrap();
        }
        let upper = finding_on(&book, &root);
        book.update("ton", Update { title: Some("Per ton".into()), ..Default::default() });
        assert!(!book.is_outdated(&upper), "it does not rest on freight");
        compact(&mut book, "o3", &root, &["east", "freight"], "selected");
        book.approve("o3", "now").unwrap();
        let newest = book.children(&root).filter(|child| child.is_finding()).last().unwrap().id.clone();
        assert!(book.is_outdated(&newest));
    }

    #[test]
    fn the_branch_can_fold_with_the_same_step_and_undo_opens_it() {
        let mut book = plan();
        let root = book.root_id.clone();
        compact(&mut book, "o1", &root, &["east"], "branch");
        book.approve_and_fold("o1", "now").unwrap();
        assert!(book.nodes["east"].collapsed && book.nodes["ton"].collapsed && !book.nodes["west"].collapsed);
        book.undo_for_person("o1").unwrap();
        assert!(!book.nodes["east"].collapsed && !book.children(&root).any(|child| child.is_finding()));
    }

    #[test]
    fn an_agent_reads_findings_with_their_sources() {
        let mut book = plan();
        let root = book.root_id.clone();
        compact(&mut book, "o1", &root, &["east"], "selected");
        book.approve("o1", "now").unwrap();
        book.update("east", Update { title: Some("East".into()), ..Default::default() });
        let finding = finding_on(&book, &root);
        let row = tools::look(&book, "read", &json!({ "ids": [finding] }))["rows"][0].clone();
        assert_eq!((&row["kind"], &row["sources"]), (&json!("finding"), &json!([{ "id": "east", "title": "East", "is_outdated": true }])));
    }
}
