# Commonplace

A macOS app in which a person opens a document on a canvas and asks about it. Each answer is a new document that the person can ask about too.

## Canvases

**Canvas**:
A set of **Documents** that a person opens, saves and shares as one thing.
_Avoid_: Book, project, board

**Document**:
One text or PDF in a **Canvas**. A person opened or pasted it, an **Agent** sent it, or it is an **Answer** or a **Note**.
_Avoid_: Node, page

**Starting Document**:
A **Document** that has no **Source**, such as one that was opened, or a **Note** or the **Answer** to a **Question** in empty space. A **Canvas** can have any number of them.
_Avoid_: Root, first document

**Canvas File**:
The `.canvas` file that a **Canvas** is saved in. A new **Canvas** has none until the person saves it.
_Avoid_: Document, book file

**Working Copy**:
The app's own copy of a **Canvas** that is open or has no **Canvas File** yet.
_Avoid_: Cache, draft, backup

**Snapshot**:
A copy of a **Canvas** as one HTML file, which a browser shows without loading anything else and the app can open as a new **Canvas**.
_Avoid_: Web page, export

## Canvas View

**Canvas View**:
The view that shows the **Documents** of a **Canvas** as **Cards** on an endless surface.
_Avoid_: Canvas (for the surface), board, workspace

**Card**:
A **Document** as it is shown at its place in the **Canvas View**.
_Avoid_: Node, tile

**Branch**:
A **Card** with everything below it: the **Documents** that are about it, those about them, and so on, **Docked Notes** included.
_Avoid_: Subtree, thread, child

**Selected Card**:
The one **Card** with the blue edge, which commands, dragging and scrolling apply to.
_Avoid_: Active card, current card, engaged card

**Pinned Window**:
The window in which a **Card** stays in one place on the screen while the **Canvas View** moves. The **Card** keeps its own place in the **Canvas View**.
_Avoid_: Floating card, pinned card

**Collapsed Card**:
A **Card** that shows only its head.
_Avoid_: Folded card, closed card

**Stack**:
A **Branch** whose **Cards** are all collapsed and lie close below each other.
_Avoid_: Folded branch, group

**Auto-collapse**:
The collapse of a **Branch** that the person has left alone for a while. A **Branch** stays open while it has an **Unread Document**, an unfinished **Answer**, a **Pinned Window** or words that were not sent.
_Avoid_: Auto-tidy, auto-fold

**Tidy Up**:
The rearrangement of **Cards** that puts **Answers** and **Notes** about a **Passage** or an **Area** beside their **Source**, and those about the whole **Document** below it.
_Avoid_: Auto-layout, clean up

## Reader

**Reader**:
The view that shows the **Documents** of a **Trail** side by side.
_Avoid_: Sidebar, preview, fullscreen

**Trail**:
The chain of **Documents** in which each one is the **Source** of the next, from a **Starting Document** to any one **Document**.
_Avoid_: Lineage, path, thread, history

**Current Document**:
The one **Document** in the **Reader** that commands apply to. It can be any **Document** of the **Trail**, not only the last.
_Avoid_: Active document, selected document

**Read Alone**:
The state of the **Reader** in which it shows one **Document** without the rest of its **Trail**.
_Avoid_: Focus mode, solo

## Questions and answers

**Question**:
What a person asks about a **Passage**, an **Area** or a whole **Document**. A **Question** in empty space on the **Canvas View** is about no **Document**.
_Avoid_: Ask (as a noun), prompt, request, query

**Answer**:
The **Document** that answers a **Question**. A **Provider** or an **Agent** writes it, and the person can change it by hand.
_Avoid_: Response, reply, result

**Source**:
The one **Document** that a **Question** or another **Document** is about, with the **Passage** or **Area** in it if there is one.
_Avoid_: Parent, origin

**Passage**:
Text that a person selected in a **Document** to ask about, write about or react to.
_Avoid_: Selection (once it is asked about), anchor, quote

**Area**:
A rectangle that a person drew on a page of a PDF to ask about, write about or react to.
_Avoid_: Region, crop

**Highlight**:
The color over a **Passage** or an **Area** that leads to the **Answer**, **Note** or **Reaction** about it. Words in a **Diagram** or a **Visual** have none.
_Avoid_: Mark, annotation

**Follow-up**:
A **Question** about a whole **Document** and not about a **Passage** or an **Area** in it.
_Avoid_: Reply, continuation

**Quick Question**:
A name and an **Instruction** that the person stores, to ask a **Question** with one key or click.
_Avoid_: Lens, preset, template

**Instruction**:
The stored words that a **Quick Question** or a **Reaction** gives to whoever answers.
_Avoid_: Prompt

**Attachment**:
A picture that a person adds to a **Question**.
_Avoid_: Asset, upload

**Unread Document**:
A finished **Answer**, or a **Document** other than a **Note** that an **Agent** sent, that the person has not yet clicked, scrolled, selected text in or opened.
_Avoid_: New answer, unseen answer, unread answer

**Rewrite**:
The act of asking a **Question** again, with the same or changed words, to get a new **Version**.
_Avoid_: Regenerate, ask again

**Retry**:
The act of asking a **Question** again because its **Answer** failed or was stopped.
_Avoid_: Rewrite (for a failure)

**Version**:
One of the **Answers** that a **Question** has had, with the words of the **Question** at that time. One **Version** is shown, and the others wait behind its **Card**, each with the rest of its **Branch**.
_Avoid_: Revision, history entry

**Edited Answer**:
A **Version** whose text the person wrote.
_Avoid_: Manual version

**Lost Passage**:
A **Passage** that a new text of its **Source** does not have, or has more than once. The person selects it again.
_Avoid_: Broken anchor, orphan

## Notes

**Note**:
A **Document** that states something and waits for no **Answer**. A person or an **Agent** writes it.
_Avoid_: Comment, annotation

**Docked Note**:
A **Note** that stays with its **Source** and has no **Card** of its own.
_Avoid_: Margin note, sticky

**Dot**:
The sign in the margin of a **Document** that opens a **Docked Note**, or in the **Reader** any **Document** about it.
_Avoid_: Marker, pin

**Reaction**:
A thumbs up or a thumbs down on a **Passage** or an **Area**, which tells whoever answers next how it was received.
_Avoid_: Rating, vote, like

## Content

**Diagram**:
A drawing in a **Document** that is written in Mermaid.
_Avoid_: Chart, visual

**Visual**:
A small HTML page inside a **Document** that explains something by its layout.
_Avoid_: Show block, widget, diagram

**Quiz**:
A question to the person inside a **Document**, with options of which one is right.
_Avoid_: Check, question

**Transcription**:
The text that a **Model** or an **Agent** writes from the pages of a PDF, and that takes their place in the **Document**.
_Avoid_: Text version, conversion

**Web Image**:
A picture that a **Document** shows from the internet. It loads only after the person allows it, whoever wrote the **Document**.
_Avoid_: Remote image

## Who answers

**Provider**:
The service or tool that the person chose in the settings and that the app asks for **Answers**. Claude Code and Codex are **Providers** when the app asks them.
_Avoid_: Agent, backend, model

**Model**:
The AI model of a **Provider** that writes an **Answer** or a **Transcription**. The person can pick a different one for each.
_Avoid_: Provider, AI

**Web Search**:
What the **Model** does when it looks something up on the internet for an **Answer**, reading web pages included. It starts only after the person allows it.
_Avoid_: Web access, browsing

**MCP Server**:
A service outside the app whose tools the **Model** may use while it writes an **Answer**. The person adds it in the settings by its address and, if it needs an account, signs in to it in the browser.
_Avoid_: Connector, plugin, integration

**Agent**:
A program outside the app that opens a **Canvas** in it and answers its **Questions** in place of the **Provider**, or sends **Documents** to a saved **Canvas**. Claude Code and Codex are **Agents** when they connect to the app.
_Avoid_: Provider, assistant, bot

**Session**:
The time from when an **Agent** opens a **Canvas** until the person or the **Agent** ends it. New **Questions** in that time wait for the **Agent** and do not go to the **Provider**.
_Avoid_: Connection, conversation

## Sizes and fonts

**Reading Size**:
The person's own text size, which applies to every **Document**.
_Avoid_: Font size, zoom

**Text Size**:
The text size of one **Document**, on top of the **Reading Size**. A **Pinned Window** can have its own.
_Avoid_: Font scale, zoom

**Reading Font**:
The font in which the person reads **Documents** and **Questions**. Code has its own.
_Avoid_: Text font, body font

**Writing Font**:
The font in which the person writes and edits text.
_Avoid_: Editor font, code font
