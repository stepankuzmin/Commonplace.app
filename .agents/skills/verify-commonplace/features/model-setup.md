# Set up who answers

Before the first question a person chooses who answers: OpenRouter, Claude Code, Codex, Ollama or a custom endpoint. The same choices are later in the settings under `Model`.

## Sub-features

- `setup-first` shows the setup when nothing can answer yet.
- `setup-custom` connects an endpoint by its address.
- `setup-key` checks an OpenRouter key and saves it in the Keychain.
- `setup-provider-tool` uses Claude Code or Codex, with a model and how hard it thinks.
- `setup-ollama` uses models on this Mac, or offers to download one.
- `setup-model` picks a model from a list with a search field.
- `setup-pages` picks the model that reads pages of a PDF.

## How to get to it (user POV)

- Choose `Choose who answers` or `New Canvas` on the empty canvas.
- Choose `Settings` at the top right, press Command-comma, or choose `Settings…` in the `Commonplace` menu. Then choose `Model`.
- Choose `Open settings` in the search.
- Ask a question that the provider refuses because of the key. The settings open by themselves.

## Driving it with verify

Preconditions:

- `$V launch NAME --new`

- **First start.** Run `u press "Choose who answers"`. A window named `Settings` shows the group `Where answers come from` with five providers.
- **Wrong key.** Run `u click 700 396`, `u type sk-ant-wrong` and `u key enter`. `u read` shows that it looks like an Anthropic key.
- **Good key.** In a new launch, enter `sk-or-v1-` followed by 26 letters in the same way. `u read` shows `Connected` and `Stand-in`, and `u tree` has `Remove the saved key`. `security find-generic-password -s "Commonplace $(find /tmp/commonplace-* -lname "$PWD/build/verify/NAME/data")"` finds an entry for `openrouter`.
- **Finish.** Run `u scroll 728 500 0 -100` and `u press "Finish setup"`. The window closes and the empty canvas says `Model settings` instead of `Choose who answers`.
- **Codex.** Run `u press Codex` with the settings open. `GPT Fake` and the choices `Low`, `Medium` and `X-High` appear.
- **Custom endpoint.** Run `u scroll 728 500 0 -300` and `u press "Custom endpoint"`, and scroll again. Take the place of the field `https://api.example.com/v1` from `u tree`, click it, type the text of `build/verify/NAME/address` and press Enter. `u tree` has a button `stand-in` for the model. `Finish setup` works as above.
- **Model list.** Run `u press stand-in`. A field `Search models on this endpoint…` appears with `Stand-in` and `Stand-in without pictures` below it.

## Gotchas

- The list of providers scrolls. A press on one that is out of sight closes the settings.
- A key is checked and saved a moment after the last letter, also without Enter. An address counts after Enter. Leaving the field saves it too, but not in a window in the background.
- The key goes into the real Keychain, under a name with the short link to the data folder in it. `$V stop NAME` deletes it.
- `Ollama` asks the real server at `localhost:11434` if one runs. `Download model` would download gigabytes. Do not press it.
- Not driven yet: a refused key while asking, Claude Code, Ollama, removing a key, the model for pages, and an endpoint that needs a key.
