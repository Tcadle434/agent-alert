.PHONY: fmt test daemon snapshot desktop

fmt:
	cargo fmt

test:
	cargo test -p agent-alert-core -p agent-alert-cli

daemon:
	cargo run -p agent-alert-cli -- daemon

snapshot:
	cargo run -p agent-alert-cli -- snapshot

desktop:
	cd apps/desktop && npm run tauri dev
