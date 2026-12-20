.DEFAULT_GOAL := help
.RECIPEPREFIX := >
export CARGO_TARGET_DIR := $(CURDIR)/target
.PHONY: help setup format lint test check build clean release-check release demo rehearse
help: ## List local targets
>@awk -F ':.*## ' '/^[a-z-]+:.*## /{printf "%-16s%s\n", $$1,$$2}' Makefile
setup: ## Fetch the locked dependencies
>cargo fetch --locked
format: ## Format Rust
>cargo fmt --all
lint: ## Check formatting and Clippy
>cargo fmt --all -- --check
>cargo clippy --workspace --locked --all-targets --all-features -- -D warnings
test: ## Run offline fixtures and loopback HTTP tests
>cargo test --workspace --locked --all-features
>cargo test --locked --no-default-features
>cargo check -p roest-client --locked --no-default-features
>cargo check -p roast-formats --locked --no-default-features --features tables
>cargo check -p roast-analysis --locked --no-default-features
>bash scripts/dependencies.sh
>cargo check --locked --no-default-features --features sqlite
demo: ## Verify the synthetic offline import workflow
>cargo test --locked --test replay offline_export_and_incremental_sync
>cargo run --locked -p roast-formats --example artisan-analysis
check: lint test ## Run local and CI quality gates
build: ## Compile optimized CLI and library
>cargo build --locked --release
clean: ## Clean only project Cargo outputs
>test ! -L target && cargo clean --target-dir ./target
release-check: check build ## Verify CLI, source package and notes
>bash scripts/release.sh check
rehearse: release-check ## Dry-run crates.io packaging and install in a temporary directory
>bash scripts/rehearse.sh
release: release-check ## Prepare checksummed local artifacts
>bash scripts/release.sh prepare
