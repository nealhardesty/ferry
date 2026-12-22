# The ferry command-line tool: its tests, and the check of what it writes
# into a vault against the official Cryptomator tool (SPEC §8.1, SPEC §10.6).

##@ Command-line tool

.PHONY: cli-test
cli-test: ## The API's and the command-line tool's tests, the built binary end to end
	$(call say,Testing ferry-ffi and ferry-cli)
	@$(CARGO) test $(CARGO_MANIFEST) -p ferry-ffi -p ferry-cli --locked $(CARGO_PROFILE_FLAG)

.PHONY: cli-official
cli-official: ## The official tool reads what `ferry vault` and `ferry put` wrote (needs CRYPTOMATOR_CLI)
	@test -n "$(CRYPTOMATOR_CLI)" || { echo "cli-official: set CRYPTOMATOR_CLI to the official cryptomator-cli executable (see mk/vault.mk)"; exit 1; }
	$(call say,Checking a vault written by the ferry command with the official Cryptomator tool)
	@CRYPTOMATOR_CLI="$(CRYPTOMATOR_CLI)" $(CARGO) test $(CARGO_MANIFEST) -p ferry-cli --locked --test official -- --nocapture

.PHONY: cli-install
cli-install: ## Builds ferry in release mode and says where it is
	$(call say,Building the ferry command-line tool)
	@$(CARGO) build $(CARGO_MANIFEST) -p ferry-cli --locked --release
	@echo "built: $(CORE)/target/release/ferry"
