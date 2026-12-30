APP = build/Commonplace.app
BENCH = build/CommonplaceBench.app
# The app shows it after its version.
COMMIT = $(shell git rev-parse --short HEAD)

.PHONY: app install test warm bench bench-app check-edit check check-push check-ci check-strength hooks
app:
	COMMONPLACE_COMMIT=$(COMMIT) cargo build --release
	scripts/bundle.sh target/release/commonplace $(APP) com.github.stepankuzmin.Commonplace

# Replaces the installed app. One that is running stays the old one until it starts again.
install: app
	rm -rf /Applications/Commonplace.app
	cp -R $(APP) /Applications/

test:
	cargo test --workspace

# Run once in a new git worktree, before the first build.
warm:
	scripts/warm.sh

# A copy of the app that writes down its frames. It has its own identifier and data.
bench-app:
	COMMONPLACE_COMMIT=$(COMMIT) CARGO_TARGET_DIR=target/bench cargo build --release --features bench
	scripts/bundle.sh target/bench/release/commonplace $(BENCH) com.github.stepankuzmin.Commonplace.Bench

# Takes over the pointer and the keyboard focus. TESTS="pan zoom" runs only those tests.
bench: bench-app
	cargo run --release -p commonplace-bench -- $(BENCH) $(TESTS)

# The checks in CONSTRAINTS.md: after an edit, before work is handed back, before a push, on GitHub, and on GitHub every night.
check-edit:
	node scripts/check.mjs edit

check:
	node scripts/check.mjs handoff

check-push:
	node scripts/check.mjs push

check-ci:
	node scripts/check.mjs ci

check-strength:
	node scripts/check.mjs strength

# Runs check-push before each push from this clone.
hooks:
	git config core.hooksPath scripts/hooks
