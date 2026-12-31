# Settings

The settings hold what belongs to the person and not to a document: theme, reading size, fonts, auto-collapse, quick questions and drawing with Codex. Who answers is in [model-setup.md](./model-setup.md).

## Sub-features

- `settings-theme` follows the Mac, or is always light or dark.
- `settings-reading-size` scales the text of every card.
- `settings-fonts` changes the font for reading and the font for writing.
- `settings-auto-collapse` collapses branches that the person has left.
- `settings-questions` changes, adds, removes and restores quick questions.
- `settings-images` lets agents draw pictures.

## How to get to it (user POV)

- Choose `Settings` at the top right, or press Command-comma.
- Choose `Settings…` in the `Commonplace` menu.
- Choose `Open settings` in the search.
- Choose `Toggle theme` at the top right, or press Command-Shift-L, for the theme alone.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Open.** Run `u key cmd-,`. A window `Settings` has the tabs `Appearance`, `Canvas`, `Quick questions`, `Images` and `Model`.
- **Theme.** Run `u press Appearance` and `u press Dark`. `u shot dark.png` is dark, and `preferences.json` in the data folder has `"theme":"dark"`.
- **Reading size.** Run `u press "Increase reading size"`, close the settings and compare `u shot` with one from before.
- **Fonts.** Run `u press "Reading font: Charter"`, `u wait "Andale Mono"`, `u type georgia` and `u key enter`. The button is `Reading font: Georgia`, `preferences.json` has `"reading-font":"Georgia"`, and `u shot` shows the cards in Georgia. `u press "Writing font: Menlo"` does the same for the fields in which a person writes. The line with `Default` takes the choice back. `Fira Code` and `Writer` are in both lists on every Mac, because they come with the app.
- **Auto-collapse.** Run `u press Canvas` and `u press Auto-collapse`. The box changes from 0 to 1, and `preferences.json` has `"auto-tidy":"on"`.
- **Quick question.** Run `u press "Quick questions"` and `u press Explain`. Two fields hold its label and its instruction, with `Remove` and `Done` below. `u press Remove` takes it away, and a button `Bring Explain back` appears. Press it. `Explain` is there again.
- **Draw with Codex.** Run `u press Images` and `u press "Draw with Codex"`. The box changes from 0 to 1.
- **Close.** Run `u key escape`. Open the settings again and run `u click 30 400` beside them. They close too. After `quit` and `launch NAME` the choices are the same.

## Gotchas

- The shortest delay of auto-collapse is 30 seconds, and the current trail never collapses. Work in another branch and wait longer than the delay.
- Use `press Canvas` to open the settings tab.
- `System` cannot be tested by changing the theme of the Mac without permission.
- Not driven yet: a branch that collapses by itself, adding quick questions, and own questions for follow-ups.
