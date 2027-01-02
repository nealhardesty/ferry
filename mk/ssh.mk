# A computer over SSH (ARCHITECTURE §7.10): the tests that need no server,
# among them a computer made for the test that dies at every request in turn,
# and the tests against the containers.

##@ SSH

SSH_CARGO := -p ferry-store --features ssh --locked

.PHONY: ssh-test
ssh-test: ## The SSH backend's tests that need no server
	$(call say,Testing the SSH backend without a server)
	@$(CARGO) test $(CARGO_MANIFEST) $(SSH_CARGO) $(CARGO_PROFILE_FLAG) --lib backend::ssh
	@$(CARGO) test $(CARGO_MANIFEST) $(SSH_CARGO) $(CARGO_PROFILE_FLAG) --test ssh_faults --test ssh_shell

.PHONY: ssh-lint
ssh-lint: ## Clippy on the SSH backend with warnings as errors
	$(call say,Running Clippy on the SSH backend)
	@$(CARGO) clippy $(CARGO_MANIFEST) $(SSH_CARGO) --all-targets -- -D warnings

.PHONY: test-ssh
test-ssh: ## SSH tests against the containers of make stores-up
	@$(SCRIPTS)/stores/test.sh ssh

.PHONY: test-tmux
test-tmux: ## Terminal sessions that last, in tmux 2.3 to 3.6 (containers of make stores-up)
	$(call say,Testing terminal sessions that last in tmux)
	@eval "$$($(SCRIPTS)/stores/env.sh)"; \
	 $(CARGO) test $(CARGO_MANIFEST) --locked -p ferry-ffi --lib ssh::lasting -- --nocapture --test-threads=1
