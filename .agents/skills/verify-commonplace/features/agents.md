# Agents

Claude Code and Codex start `Commonplace mcp` and use its tools. An agent opens a Canvas in the running app, waits, and answers the Questions that a person asks there. It can list the titles of the other Canvases, but it has to open one to read or change it.

## Sub-features

- `agent-open` shows a Document that an agent wrote or opened from a Canvas File (`.canvas`).
- `agent-answer` sends a Question to the agent and shows its Answer.
- `agent-end` ends the Session, and the Canvas stays saved.
- `agent-away` saves Questions while the agent is gone.
- `agent-stored` lists the titles of saved Canvases for an agent. Only a script on the command line reads and changes one that nobody opened.
- `agent-suggest` shows what an agent or a script wants to change in the person's words.

## How to get to it (user POV)

- Connect the agent once with `claude mcp add` or `codex mcp add`, as the README says.
- Ask the agent to open a Canvas in Commonplace.
- Ask in the Canvas View as in [ask.md](./ask.md).
- Choose `Done` at the top right. Its label is `End the session (the canvas stays saved)`.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Open.** Run `$V agent NAME > build/verify/NAME/evidence/agent.txt &` and `u wait glaciers`. The Card is `From the agent`, and `End the session (the canvas stays saved)` is at the top right.
- **Ask.** Click the text of the Card, then run `u key tab`, `u type "How cold?"` and `u key cmd-enter`. Then `u wait "agent answered"`. A Card `Agent answer` shows `“How cold?”`. `agent.txt` has `question: How cold?`, and `provider.jsonl` has no new Question.
- **End.** Run `u press "End the session (the canvas stays saved)"`. `agent.txt` ends with `"status":"session_closed"` and `"reason":"done"`, and the script ends by itself. `u read` shows `Session ended`.

- **Suggest from a script.** After **Ask**, take the short link to the data folder with `find /private/tmp -maxdepth 1 -lname "$PWD/build/verify/NAME/data"` and the canvas ID from `build/verify/NAME/data/books`. Run `COMMONPLACE_APP_DIR=LINK build/CommonplaceBench.app/Contents/MacOS/Commonplace tool read --canvas ID`, and then `tool change` with its `revision`, an `operation_id` and an `edit` of the first Card. It prints `needs_confirmation`, and the window has `1 change to review`. Run `u press Apply`. The Card has the new words, and the same command again prints `"status":"saved"`.

## Gotchas

- Set `COMMONPLACE_APP_DIR` in every command that runs the program itself. Without it, the program uses the person's real Canvases. Use the short link, because the path of a socket has a limit.

- The script is a stand-in with fixed answers. It proves the connection and the app, not a real Claude Code or Codex.
- `agent.jsonl` has every message in both directions. Read it when nothing happens.
- `tests/mcp_stdio.rs` and `tests/mcp_live.rs` cover the tools for saved canvases and a lost connection without a window.
- Not driven yet: `agent-away`, pictures from Codex, the display of how full the agent's memory is, and a Transcription of a PDF by an agent.
