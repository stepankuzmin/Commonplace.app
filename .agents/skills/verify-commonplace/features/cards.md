# Cards

Every document is a card that a person can move, resize, rename, fold, pin to the window, or delete together with its branch.

## Sub-features

- `card-move` moves a card, or a whole branch with Shift.
- `card-resize` changes its size at the bottom right corner.
- `card-rename` changes its title.
- `card-text-size` changes the size of its text.
- `card-fold` folds a card, its branch or only what is below it.
- `card-pin` keeps a card in its place in the window.
- `card-delete` deletes a branch and takes that back.

## How to get to it (user POV)

- Click a card, then drag its top or its bottom right corner.
- Choose `Card menu` at the top right of a card.
- Choose `Collapse card` or `Expand card` at the top of a card, or right-click it for the branch.
- Double-click the title to rename.
- Choose `Undo` in the message after deleting, or press Command-Z.

## Driving it with verify

Preconditions:

- The baseline launch, and the placed note from [notes.md](./notes.md).

- **Move.** Run `u click 700 110` and `u drag 700 110 760 150`. The heading `tour` in `u tree` has moved by 60 and 40. The note has not.
- **Move the branch.** Take the new place of the heading and drag from 60 points right of it with `shift` at the end. Both headings move by the same distance.
- **Resize.** Take the middle and the size of the card from `u tree` and `u shot`, and drag its bottom right corner. The middle of the group `tour` changes.
- **Menu.** Run `u press "Card menu"`. A menu `Card actions` appears.
- **Rename.** Run `u press Rename`, `u type "New title"` and `u key enter`. The heading is `New title`.
- **Text size.** Open the menu and run `u press "Increase text size"`. The text on the card is larger, and `nodes[0].commonplace.font_scale` in the saved `.canvas` file for `tour` is 1.1.
- **Fold.** Run `u press "Collapse card"`. The card has only its top and a button `Expand card`. `Collapse branch` in the menu folds every card below it too, and `Expand branch` puts them back.
- **Pin.** Open the menu and run `u press "Pin window"`. The card is in the group `Pinned windows`. Run `u scroll 1100 700 -200 0`. The pinned card stays where it is. Run `u press "Unpin window"`. The group is gone.
- **Delete.** Open the menu of the note with `u press "Card menu" 2` and run `u press "Delete branch"`. A message `Branch removed` has a button `Undo`. Run `u press Undo`. The card is back.

## Gotchas

- The first document has no `Delete branch`.
- The numbers of `Card menu` follow the order of the cards in `u tree`. A pinned card comes last.
- `u shot` proves the new size better than `u tree`, which has only the middle.
- Not driven yet: right-clicking, renaming with a double-click, Command-Z after deleting, `Collapse children`, `Focus original on canvas`, and changing a pinned window's size.
