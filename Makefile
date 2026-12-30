APP = build/Commonplace.app
BENCH = build/CommonplaceBench.app

.PHONY: app test warm bench bench-app check-edit check check-push check-ci check-breaks check-strength hooks
app:
	cargo build --release
	scripts/bundle.sh target/release/commonplace $(APP) com.github.stepankuzmin.Commonplace

test:
	cargo test --workspace

# Run once in a new git worktree, before the first build.
warm:
	scripts/warm.sh

# A copy of the app that writes down its frames. It has its own identifier and data.
bench-app:
	CARGO_TARGET_DIR=target/bench cargo build --release --features bench
	scripts/bundle.sh target/bench/release/commonplace $(BENCH) com.github.stepankuzmin.Commonplace.Bench

# Takes over the pointer and the keyboard focus. TESTS="pan zoom" runs only those tests.
bench: bench-app
	cargo run --release -p commonplace-bench -- $(BENCH) $(TESTS)

# The checks in CONSTRAINTS.md: after an edit, before work is handed back, before a push, and on GitHub.
check-edit:
	node scripts/check.mjs edit

check:
	node scripts/check.mjs handoff

check-push:
	node scripts/check.mjs push

check-ci:
	node scripts/check.mjs ci

# PART=0/4 tries the first of four parts of the deliberate breaks.
check-breaks:
	node scripts/check.mjs breaks $(PART)

# Adds up the parts that check-breaks has tried.
check-strength:
	node scripts/check.mjs strength

# Runs check-push before each push from this clone.
hooks:
	git config core.hooksPath scripts/hooks
