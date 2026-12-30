# The model works on the Canvas

While the model answers, it can add and arrange Cards, suggest changes that wait for the person, and bring what a Branch taught back into the Card above it.

## Sub-features

- `model-add` shows what the model added, with Undo.
- `model-suggest` shows a suggested change until the person decides.
- `finding-edit` changes the words of a finding before it is applied.
- `finding-apply` puts a finding on the Card above, and can collapse the Branch.
- `finding-sources` names the Cards that a finding was made from and leads to them.
- `model-reach` gives the model other Canvases and files, and turns the web on until the app quits.

## How to get to it (user POV)

- Ask a question as in [ask.md](./ask.md) that wants something done.
- Choose `1 change to review` at the top right to see a suggestion again after `Decide later`.
- Choose the Dot on a Card to read a finding.
- Choose `What the model may use` at the top right.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Add.** Run `u press "Ask or note about this document"`, `u type "ADD a card"`, `u key cmd-enter` and `u wait "added a card"`. A Card `From the model` stands in the Canvas View, and the message has `Undo`. Run `u press Undo`. The Card is gone.
- **Suggest.** Ask `How fast?` below `tour` and wait for `Stand-in answer`. Below that answer, ask `COMPACT this branch` with `u press "Ask or note about this document" 2`. `u wait "1 change to review"`. The panel has `Bring back into “tour”` with the text, `Made from`, `Discard`, `Edit`, `Apply and collapse the branch` and `Apply`.
- **Edit.** Run `u press Edit` and `u type " Really"`. The words are in a field. `Apply` puts the changed words on the Card.
- **Apply and collapse.** Run `u press "Apply and collapse the branch"`. The message is `The model brought back a finding.`, two Cards have `Expand card`, and `tour` has the button `Note on this card`.
- **Sources.** Run `u press "Note on this card"`. The Note shows the text and `Made from` with `Stand-in answer`.
- **After a restart.** Run `$V quit NAME` and `$V launch NAME`. The Note and the collapsed Cards are still there.
- **Reach.** Run `u press "What the model may use"` and `u press "Use the web until you quit"`. The button at the top is `What the model may use · the web is on`. After a restart it is `What the model may use` again.

## Gotchas

- The stand-in calls tools with fixed arguments. It proves the app, not that a real model chooses well.
- Not driven yet: a Canvas or a file that the person adds, a suggestion that does not fit any more, the test of a typed model, and tools of Claude Code and Codex.
