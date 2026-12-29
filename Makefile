.PHONY: check fmt clippy test

check: fmt clippy test

fmt:
	cargo fmt --all -- --check

clippy:
	cargo clippy --all-targets --locked -- -D warnings
	cargo clippy --all-targets --locked --all-features -- -D warnings

test:
	cargo test --all-targets --locked --all-features
