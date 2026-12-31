//! A linked follow-up row reads the selection row but keeps its own edits.
use crate::{
    book::{QUICK_QUESTIONS, Document},
    store::Store,
};
use serde_json::{Value, json};
use std::sync::RwLock;

const PRESETS: &str = "ask-presets-v1";
const REACTIONS: &str = "reaction-prompts-v1";
pub const THUMBS: [(&str, &str, &str); 2] = [
    ("up", "👍", "This landed well — use a similar approach."),
    ("down", "👎", "This didn't land — take a different approach."),
];

#[derive(Clone)]
pub struct Question {
    pub key: &'static str,
    pub label: String,
    pub instruction: String,
    pub removed: bool,
}

impl Question {
    pub fn built_in(key: &str) -> Option<Self> {
        QUICK_QUESTIONS
            .into_iter()
            .chain(THUMBS)
            .find(|entry| entry.0 == key)
            .map(|(key, label, instruction)| Self {
                key,
                label: label.into(),
                instruction: instruction.into(),
                removed: false,
            })
    }

    pub fn reaction(&self) -> bool {
        matches!(self.key, "up" | "down")
    }
}

#[derive(Clone)]
pub struct Questions {
    pub linked: bool,
    selection: Vec<Question>,
    followup: Vec<Question>,
}

impl gpui::Global for Questions {}

/// What the quick questions are called now. Cards are laid out on threads that cannot see the global.
static NAMES: RwLock<Vec<(bool, &str, String)>> = RwLock::new(vec![]);

/// What was asked, as the person sees it: their own words, or the name of the quick question.
pub fn asked(document: &Document) -> Option<String> {
    typed(document).map(str::to_string).or_else(|| quick(document))
}

/// The person's own words.
pub fn typed(document: &Document) -> Option<&str> {
    document.origin["question"].as_str().map(str::trim).filter(|question| !question.is_empty())
}

/// The name of the quick question.
pub fn quick(document: &Document) -> Option<String> {
    let (is_selection, key) = (!document.is_followup(), document.origin["lens"].as_str().filter(|key| !key.is_empty())?);
    let names = NAMES.read().expect("no thread panics with it");
    let named = names.iter().find(|(selection, known, _)| *selection == is_selection && *known == key).map(|(.., name)| name.clone());
    Some(named.unwrap_or_else(|| QUICK_QUESTIONS.iter().find(|(known, ..)| *known == key).map_or(key, |(_, name, _)| name).to_string()))
}

impl Default for Questions {
    fn default() -> Self {
        let followup: Vec<_> = QUICK_QUESTIONS.into_iter().filter_map(|(key, ..)| Question::built_in(key)).collect();
        let mut selection = followup.clone();
        selection.extend(THUMBS.into_iter().filter_map(|(key, ..)| Question::built_in(key)));
        Self {
            linked: true,
            selection,
            followup,
        }
    }
}

impl Questions {
    pub fn load(store: &Store) -> Self {
        let prefs = store.preferences();
        let read = |key| prefs.get(key).and_then(|v| serde_json::from_str::<Value>(v.as_str()?).ok()).unwrap_or_default();
        let (sets, reactions) = (read(PRESETS), read(REACTIONS));
        let mut questions = Self {
            linked: sets["linked"] != false,
            ..Default::default()
        };
        for (selection, name) in [(true, "selection"), (false, "followup")] {
            for (key, ..) in QUICK_QUESTIONS.into_iter().chain([("custom", "", "")]) {
                let item = &sets[name][key];
                if let (Some(label), Some(instruction)) = (item["label"].as_str(), item["instruction"].as_str()) {
                    questions.edit(selection, key, label, instruction);
                    questions.remove(selection, key, item["removed"] == true);
                }
            }
        }
        for (key, glyph, _) in THUMBS {
            if let Some(text) = reactions[key]["instruction"].as_str() {
                questions.edit(true, key, glyph, text);
            }
        }
        questions.name();
        questions
    }

    fn name(&self) {
        let names = [true, false].into_iter().flat_map(|selection| self.set(selection).iter().map(move |question| (selection, question.key, question.label.clone())));
        *NAMES.write().expect("no thread panics with it") = names.collect();
    }

    pub fn save(&self, store: &Store) -> anyhow::Result<()> {
        self.name();
        let mut sets = json!({"version":1,"linked":self.linked,"selection":{},"followup":{}});
        let mut reactions = json!({"version":1});
        for (items, name) in [(&self.selection, "selection"), (&self.followup, "followup")] {
            for item in items {
                if item.reaction() {
                    reactions[item.key] = json!({"instruction":item.instruction});
                } else {
                    sets[name][item.key] = json!({"label":item.label,"instruction":item.instruction,"removed":item.removed});
                }
            }
        }
        store.set_preference(PRESETS, Some(&sets.to_string()))?;
        store.set_preference(REACTIONS, Some(&reactions.to_string()))
    }

    fn set(&self, selection: bool) -> &[Question] {
        if selection || self.linked { &self.selection } else { &self.followup }
    }

    pub fn find(&self, selection: bool, key: &str) -> Option<&Question> {
        self.set(selection).iter().find(|q| q.key == key)
    }

    pub fn visible(&self, selection: bool) -> impl Iterator<Item = &Question> {
        self.set(selection).iter().filter(|q| !q.removed && !q.reaction()).take(3)
    }

    pub fn edit(&mut self, selection: bool, key: &str, label: &str, instruction: &str) {
        let set = if selection { &mut self.selection } else { &mut self.followup };
        let (label, instruction) = (label.trim(), instruction.trim());
        if label.is_empty() || instruction.is_empty() {
            return;
        }
        let label = label.chars().take(80).collect();
        let instruction = instruction.chars().take(4000).collect();
        if let Some(question) = set.iter_mut().find(|q| q.key == key) {
            (question.label, question.instruction) = (label, instruction);
        } else if key == "custom" {
            set.push(Question {
                key: "custom",
                label,
                instruction,
                removed: false,
            });
        }
    }

    pub fn remove(&mut self, selection: bool, key: &str, removed: bool) {
        let set = if selection { &mut self.selection } else { &mut self.followup };
        if key == "custom" && removed {
            set.retain(|q| q.key != key);
        } else if let Some(q) = set.iter_mut().find(|q| q.key == key) {
            q.removed = removed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linking_keeps_independent_followups_and_restoring_retains_the_custom_slot() {
        let mut presets = Questions { linked: false, ..Questions::default() };
        presets.edit(false, "eli5", "Why?", "Give the reason.");
        presets.remove(true, "explain", true);
        presets.edit(true, "custom", "Relate", "Give analogies.");
        assert_eq!(presets.visible(true).map(|p| p.key).collect::<Vec<_>>(), ["eli5", "deeper", "custom"]);
        presets.linked = true;
        assert_eq!(presets.visible(false).next().unwrap().label, "ELI5");
        presets.remove(true, "explain", false);
        assert_eq!(presets.visible(true).last().unwrap().key, "deeper");
        presets.remove(true, "eli5", true);
        assert_eq!(presets.visible(true).last().unwrap().label, "Relate");
        presets.linked = false;
        assert_eq!(presets.find(false, "eli5").unwrap().instruction, "Give the reason.");
    }

    #[test]
    fn changes_survive_restart_and_blank_edits_do_not_overwrite_them() {
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        let mut presets = Questions::default();
        presets.edit(true, "up", "👍", " Repeat this. ");
        presets.edit(true, "up", "👍", "");
        presets.edit(true, "deeper", "X", &"ab".repeat(3000));
        presets.remove(true, "eli5", true);
        presets.save(&store).unwrap();
        let questions = Questions::load(&store);
        assert_eq!(questions.find(true, "up").unwrap().instruction, "Repeat this.");
        assert_eq!(questions.find(true, "deeper").unwrap().instruction.len(), 4000);
        assert_eq!(questions.visible(false).count(), 2);
        let mut canvas = crate::book::Canvas::new("t", "text", None);
        let ask = |id: &str, question: &str| crate::book::Ask { document_id: id.into(), parent_id: Some(canvas.root_id.clone()), quick_question: Some("deeper".into()), question: question.into(), ..Default::default() };
        let asks = [ask("named", ""), ask("own", "Why?")];
        asks.into_iter().for_each(|ask| canvas.ask(ask, "now").unwrap());
        assert_eq!((asked(canvas.document("named").unwrap()).as_deref(), asked(canvas.document("own").unwrap()).as_deref()), (Some("X"), Some("Why?")));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
