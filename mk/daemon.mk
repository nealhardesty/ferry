# The daemon of the command-line tool (core/crates/ferry-daemon, ARCHITECTURE §15).

##@ Daemon

.PHONY: daemon-test
daemon-test: ## The daemon's tests: real processes, every command alone and through a daemon
	$(call say,Testing the daemon, the lock on the data folder and the setup file)
	@$(CARGO) test $(CARGO_MANIFEST) -p ferry-wire -p ferry-config -p ferry-daemon -p ferry-tui -p ferry-cli --locked $(CARGO_PROFILE_FLAG)
