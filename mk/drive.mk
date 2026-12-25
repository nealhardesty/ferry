# The Google Drive backend (ARCHITECTURE §7.5): its tests without Google,
# and the sign-in that `make test-drive` (mk/core.mk) needs.
#
# The backend is behind ferry-store's `drive` feature, which the workspace
# build does not turn on. These targets do.

##@ Drive

DRIVE_CARGO := -p ferry-store --features drive --locked

.PHONY: drive-test
drive-test: ## The Drive backend against a fake Drive: no account, no network
	$(call say,Testing the Drive backend against the fake Drive)
	@$(CARGO) test $(CARGO_MANIFEST) $(DRIVE_CARGO) $(CARGO_PROFILE_FLAG) --lib drive
	@$(CARGO) test $(CARGO_MANIFEST) $(DRIVE_CARGO) $(CARGO_PROFILE_FLAG) --test drive

.PHONY: drive-lint
drive-lint: ## Clippy on the Drive backend with warnings as errors
	$(call say,Running Clippy on the Drive backend)
	@$(CARGO) clippy $(CARGO_MANIFEST) $(DRIVE_CARGO) --lib --test drive --example drive_login -- -D warnings

.PHONY: drive-login
drive-login: ## Signs a TEST Google account in for test-drive (opens a browser)
	@$(SCRIPTS)/drive/login.sh
