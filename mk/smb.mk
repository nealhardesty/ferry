# The SMB backend (ARCHITECTURE §7.3): its tests without a server, and its
# integration tests against one server, a container's or your own.
#
# The backend is behind ferry-store's `smb` feature, which the workspace
# build does not turn on. These targets do. `make test-stores` (mk/core.mk)
# also runs the integration tests, with the other backends'.

##@ SMB

SMB_CARGO := -p ferry-store --features smb --locked

.PHONY: smb-test
smb-test: ## The SMB backend's tests that need no server
	$(call say,Testing the SMB backend without a server)
	@$(CARGO) test $(CARGO_MANIFEST) $(SMB_CARGO) $(CARGO_PROFILE_FLAG) --lib backend::smb
	@$(CARGO) test $(CARGO_MANIFEST) $(SMB_CARGO) $(CARGO_PROFILE_FLAG) --doc backend::smb

.PHONY: smb-lint
smb-lint: ## Clippy on the SMB backend with warnings as errors
	$(call say,Running Clippy on the SMB backend)
	@$(CARGO) clippy $(CARGO_MANIFEST) $(SMB_CARGO) --all-targets -- -D warnings

.PHONY: test-smb
test-smb: ## SMB tests against the containers, or a NAS named by FERRY_TEST_SMB_*
	@$(SCRIPTS)/smb/test.sh $(ARGS)
