APP = build/Commonplace.app
BENCH = build/CommonplaceBench.app

.PHONY: app test bench bench-app
app:
	cargo build --release
	scripts/bundle.sh target/release/commonplace $(APP) com.github.stepankuzmin.Commonplace

test:
	cargo test --workspace

# A copy of the app that writes down its frames. It has its own identifier and data.
bench-app:
	CARGO_TARGET_DIR=target/bench cargo build --release --features bench
	scripts/bundle.sh target/bench/release/commonplace $(BENCH) com.github.stepankuzmin.Commonplace.Bench

# Takes over the pointer and the keyboard focus. TESTS="pan zoom" runs only those tests.
bench: bench-app
	cargo run --release -p commonplace-bench -- $(BENCH) $(TESTS)
