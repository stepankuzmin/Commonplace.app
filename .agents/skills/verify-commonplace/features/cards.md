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

- Drag the top of a card. To resize it, click it first, then drag its bottom right corner. Double-click the corner to undo that.
- Choose `Card menu` at the top right of a card.
- Choose `Collapse card` or `Expand card` at the top of a card. Right-click that button for the whole branch.
- Choose `Rename` in the card menu.
- Choose `Undo` in the message after deleting, or press Command-Z.

## Driving it with verify

Preconditions:

- The baseline launch, and the placed note from [notes.md](./notes.md).

- **Move.** Run `u drag 700 110 760 150`. The heading `tour` in `u tree` has moved by 60 and 40. The note has not.
- **Move the branch.** Take the new place of the heading and drag from 60 points right of it with `shift` at the end. Both headings move by the same distance.
- **Resize.** Take the middle and the size of the card from `u tree` and `u shot`, and drag its bottom right corner. The middle of the group `tour` changes. An answer with a few words can be made taller than its text, and a card with a long text lower than it, down to 200 by 80. After `quit` and `launch NAME` the sizes are the same. `u click X Y 2` on the corner gives the card back the size it had before.
- **Menu.** Run `u press "Card menu"`. A menu `Card actions` appears.
- **Rename.** Run `u press Rename`, `u type "New title"` and `u key enter`. The heading is `New title`. Open the menu again, run `u press Rename`, `u key cmd-a`, `u type tour` and `u key enter`. The heading is `tour`.
- **Text size.** Open the menu and run `u press "Increase text size"`. The text on the card is larger, and `nodes[0].commonplace.font_scale` in the saved `.canvas` file for `tour` is 1.1.
- **Fold.** Run `u press "Collapse card"`. The card has only its top and a button `Expand card`. `Collapse branch` in the menu folds every card below it too, and `Expand branch` puts them back. `u right-click X Y` on `Collapse card` folds the branch too, and on `Expand card` it puts it back.
- **Pin.** Open the menu and run `u press "Pin window"`. The card is in the group `Pinned windows`. Run `u scroll 1100 700 -200 0`. The pinned card stays where it is. Run `u press "Unpin window"`. The group is gone.
- **Delete.** Count the headings in `u tree` up to the note, open its menu with `u press "Card menu" N` and run `u press "Delete branch"`. A message `Branch removed` has a button `Undo`. Run `u press Undo`. The card is back. Delete it again and run `u key cmd-z`. The card is back.

## Gotchas

- The first document has no `Delete branch`.
- The numbers of `Card menu` follow the order of the cards in `u tree`. A pinned card comes last, and a card that was used comes after the others.
- `u shot` proves the new size better than `u tree`, which has only the middle.
- Not driven yet: `Collapse children`, `Focus original on canvas`, and changing a pinned window's size.
