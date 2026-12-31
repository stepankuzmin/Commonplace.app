# Move around the canvas view

A person moves and zooms the canvas view, puts all cards in order, and can reach everything with the keyboard.

## Sub-features

- `canvas-pan` moves the canvas view.
- `canvas-zoom` zooms in, out and back to 100%.
- `canvas-fit` shows all cards.
- `canvas-tidy` puts cards in order.
- `canvas-keys` goes from card to card with Tab.
- `canvas-help` names the most important keys.

## How to get to it (user POV)

- Drag the canvas view, or the text of a card that is not selected. Or scroll with two fingers, also over such a card.
- Click a card to select it. It has a blue edge, and its text can be selected and scrolled. Press Escape or click empty space in the canvas view to leave it.
- Turn the wheel of a mouse, pinch, scroll with Control, press Command-plus, Command-minus or Command-0, or use the buttons at the top left.
- Press Shift-Command-8, or choose `Zoom to Fit` in the search.
- Choose `Tidy up layout · ⇧⌘T`, press Shift-Command-T, or choose it in the search.
- Choose `Actual Size`, `Zoom In`, `Zoom Out` or `Tidy Up` in the `View` menu.
- Choose `Keyboard Shortcuts` in the `Help` menu, or press Shift-Command-P and type `shortcuts` or `hotkeys`.
- Press an arrow to select a card, Enter to open it, Tab to write a branch, Delete to delete it and Option-Period to collapse it.

## Driving it with verify

Preconditions:

- The baseline launch, and the placed note from [notes.md](./notes.md).

- **Pan by dragging.** Run `u drag 200 600 260 640`. The heading `tour` has moved by 60 and 40.
- **Pan by scrolling.** Run `u scroll 150 600 0 -40`. The heading has moved up by 80, because the canvas view moves twice as far as two fingers.
- **Selected card.** Take a place on the text of `tour` from `u read`. Run `u drag X Y X+60 Y+40` there. The heading has moved, and no text is selected. Run `u click X Y` and `u shot active.png`. The card has a blue edge. The same drag now selects text. Run `u key escape` twice, first for the field and then for the card. The edge is gone.
- **Scroll a selected card.** Run `u key cmd-0`, `u click 520 300` and `u scroll 520 300 0 -60`. The text has moved and the heading has not. `u wheel 520 300 -2` moves the text too, and the number stays `100%`. Run `u scroll 300 400 200 0`, which starts beside the card. The canvas view moves by 400, also when the card comes under the pointer. Run `u key escape`.
- **Wheel.** Run `u wheel 150 600 1`. `u read` shows a larger number at the top left. `u wheel 150 600 -1` takes it back.
- **Zoom.** Run `u key cmd-0`. `u read` shows `100%` at the top left. `u press "Zoom in"` shows a larger number. So does `u scroll 150 600 0 40 ctrl`.
- **Show all.** Run `u key cmd-f`, `u type "Zoom to fit"` and `u key enter`. Every card is inside the window in `u shot`.
- **Tidy.** Drag the note away, then run `u key cmd-shift-t`. The note stands beside `tour` again.
- **Keyboard.** Run `u key ctrl-tab` twice and `u shot tab.png`. A blue frame is around the first button of the selected card. `u tree` does not show this.
- **Branch.** Press Escape until no card has a blue edge. Run `u key tab`, which selects a card, then `u key tab`, `u type "A branch"` and `u key enter`. A card `Note` shows `A branch` and has a blue edge.
- **Shortcuts.** Run `u key cmd-shift-p`, `u type hotkeys` and `u key enter`. The window `Keyboard Shortcuts` opens and `u tree` has `Tidy Up: ⇧⌘T`. `u key escape` closes it.

## Gotchas

- Scrolling over a selected card scrolls its text if it has more than it shows.
- The keys work only while no field or menu has the keyboard.
- Pinching cannot be sent from here. The benchmark (`make bench`) does it, but takes over the pointer.
- Not driven yet: pinching, the glide after a flick, moving a card past the edge of the window, and the `View` and `Help` menus.
