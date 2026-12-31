# Settings

The settings hold what belongs to the person and not to a document: theme, reading size, fonts, auto-collapse, quick questions, drawing with Codex, MCP servers and what may use the web. Who answers is in [model-setup.md](./model-setup.md).

## Sub-features

- `settings-theme` follows the Mac, or is always light or dark.
- `settings-reading-size` scales the text of every card.
- `settings-fonts` changes the font for reading and the font for writing.
- `settings-auto-collapse` collapses branches that the person has left.
- `settings-questions` changes, adds, removes and restores quick questions.
- `settings-images` lets agents draw pictures.
- `settings-servers` adds MCP servers whose tools the model may use, signs in to them and removes them.
- `settings-privacy` allows web search and web images until the app quits, or lets the app ask again.

## How to get to it (user POV)

- Choose `Settings` at the top right, or press Command-comma.
- Choose `Settings…` in the `Commonplace` menu.
- Choose `Open settings` in the search.
- Choose `Toggle theme` at the top right, or press Command-Shift-L, for the theme alone.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Open.** Run `u key cmd-,`. A window `Settings` has the tabs `Appearance`, `Canvas`, `Quick questions`, `Images`, `Model`, `MCP servers` and `Privacy`.
- **Theme.** Run `u press Appearance` and `u press Dark`. `u shot dark.png` is dark, and `preferences.json` in the data folder has `"theme":"dark"`.
- **Reading size.** Run `u press "Increase reading size"`, close the settings and compare `u shot` with one from before.
- **Fonts.** Run `u press "Reading font: Charter"`, `u wait "Andale Mono"`, `u type georgia` and `u key enter`. The button is `Reading font: Georgia`, `preferences.json` has `"reading-font":"Georgia"`, and `u shot` shows the cards in Georgia. `u press "Writing font: Menlo"` does the same for the fields in which a person writes. The line with `Default` takes the choice back. `Fira Code` and `Writer` are in both lists on every Mac, because they come with the app.
- **Auto-collapse.** Run `u press Canvas` and `u press Auto-collapse`. The box changes from 0 to 1, and `preferences.json` has `"auto-tidy":"on"`.
- **Quick question.** Run `u press "Quick questions"` and `u press Explain`. Two fields hold its label and its instruction, with `Remove` and `Done` below. `u press Remove` takes it away, and a button `Bring Explain back` appears. Press it. `Explain` is there again.
- **Draw with Codex.** Run `u press Images` and `u press "Draw with Codex"`. The box changes from 0 to 1.
- **MCP server.** Run `u press "MCP servers"`. Take the place of the field `https://mcp.example.com/mcp` from `u tree`, click it, type `https://mcp.deepwiki.com/mcp` and press Enter. This asks a real public server that needs no account. `u wait "Remove DeepWiki" 20`, and `u shot` shows how many tools it has. Close the settings and ask `SERVER what is in the wiki` below `tour` as in [ask.md](./ask.md). `provider.jsonl` has a request whose `tool` begins with `{"text":"Available pages for facebook/react`. After `quit` and `launch NAME` the server is still there. `u press "Remove DeepWiki"` empties `servers.json` in the data folder.
- **Privacy.** Run `u press Privacy`. `u tree` has `Ask` and `Allow until I quit` for `Web search` and again for `Web images`, and both `Ask` are 1. Run `u press "Allow until I quit" 1`. The first one is 1 now. Close the settings, run `u key cmd-shift-p` and `u type web`. The commands are `Ask Before Web Search` and `Allow Web Images Until I Quit`. After `quit` and `launch NAME` both are `Ask` again.
- **Close.** Run `u key escape`. Open the settings again and run `u click 30 400` beside them. They close too. After `quit` and `launch NAME` the choices are the same.

## Gotchas

- The shortest delay of auto-collapse is 30 seconds, and the current trail never collapses. Work in another branch and wait longer than the delay.
- Use `press Canvas` to open the settings tab.
- `System` cannot be tested by changing the theme of the Mac without permission.
- A server that needs an account opens the person's browser. Do not add one without permission.
- Not driven yet: the sign-in to an MCP server, a branch that collapses by itself, adding quick questions, and own questions for follow-ups.
