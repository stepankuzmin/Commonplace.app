Read CONSTRAINTS.md before writing code. Do not weaken it to make a change pass. Never set CONSTRAINTS_APPROVED yourself.

Use the terms in GLOSSARY.md when naming code, tools, and commands or writing UI text and documentation.

For any file search or grep in the current git-indexed directory, use fff tools. Include the known directory or module in the first search. Use definitions_only for declarations. Read more source only when the returned lines need context.

## Skills

Match the task against this list when you start, when the work changes, and before you finish. For each line that matches, read `.agents/skills/<name>/SKILL.md` in full with a file read, then follow it. The Skill tool refuses some of these names.

Design code:

- `principle-foundational-thinking`: before you write logic, choose types and data structures
- `principle-model-the-domain`: stateful logic, many branches, or one shape assumed in several files
- `principle-type-system-discipline`: design a type or a function signature
- `principle-boundary-discipline`: validation, error handling, or a framework adapter
- `principle-make-operations-idempotent`: a command, lifecycle step, or loop that can crash or retry
- `principle-redesign-from-first-principles`: fit a new requirement into an existing design
- `principle-exhaust-the-design-space`: a UI interaction or architecture decision with no precedent here
- `principle-experience-first`: a tradeoff in product, UX, or feature scope
- `codebase-design`: design a module's interface or decide where a seam goes
- `domain-modeling`: name domain terms, or edit a glossary or an ADR

Change code:

- `principle-laziness-protocol`: refactor, size a diff, or consider a new abstraction
- `principle-subtract-before-you-add`: order the steps of an addition, refactor, or rewrite
- `principle-minimize-reader-load`: review or shape code that is hard to trace
- `principle-outcome-oriented-execution`: a planned rewrite or migration in phases
- `principle-build-the-lever`: any non-trivial edit, migration, analysis, or check
- `typescript-best-practices`: read or edit a `.ts` or `.tsx` file
- `no-comments`: asked to remove comments from code

Debug and verify:

- `principle-fix-root-causes`: debug anything
- `principle-attack-the-premise`: two fixes with the same premise failed
- `benchmark-checklist`: run a benchmark, or report a speedup or a regression
- `principle-explain-the-number`: measure, report, or act on a number
- `principle-prove-it-works`: before you say a task is done
- `verify-commonplace`: check a change, reproduce a bug, or take a screenshot in the running app
- `create-verification-skill`: asked to create a skill that drives and checks an app
- `maintain-verification-skill`: asked to audit `verify-commonplace`
- `statechart`: check or draw a TLA+ model or a Lean 4 proof
- `create-formal-verification-skill`: asked to prove a property of code with a model checker or a prover
- `maintain-formal-verification-skill`: code covered by a formal check changed

Build UI:

- `ask-emil`: unsure which UI skill fits
- `ui-research`: research how the best products solve a UI question
- `prototype`: asked for several versions of a UI piece
- `emil-design-eng`: add or polish an animation, a transition, or a component's feel
- `choreograph`: several elements animate together
- `gestures`: drag, swipe, fling, or hold
- `apple-design`: springs, materials, typography, or motion in Apple's style
- `animation-vocabulary`: find the name of a motion effect
- `improve-animations`: review or fix existing motion
- `fix-layout-shift`: content moves when it should not
- `break-ui`: test a screen with worst-case data
- `learn-taste`: asked to turn design corrections into rules

Explain and write:

- `how`: explain how code works, or decide where code should live
- `technical-writing`: write or review docs, a PR description, or a commit message
- `unslop`: edit any prose, replies included
- `writing-for-agents`: edit a skill, `AGENTS.md`, or `CLAUDE.md`
- `no-prose`: asked to audit instructions for agents
- `principle-encode-lessons-in-structure`: about to write the same instruction a second time

Run the work:

- `in-your-own-words`: asked to restate the goal
- `sharpen`: asked to make a task deeper or improve a prompt
- `principle-guard-the-context-window`: large outputs, long files, or repeated reads
- `show-me-your-work`: long or unattended work
