.PHONY: test coverage

# Unit targets only; native/PTY integration requires a separate explicit task.
test:
	cargo test --workspace --lib --bins

coverage:
	cargo llvm-cov --workspace --lib --bins
