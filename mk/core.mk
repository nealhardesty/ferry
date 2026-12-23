# The Rust core and the command-line tool (core/).

##@ Core

.PHONY: core-build
core-build: ## Builds the workspace for this machine
	$(call say,Building the core ($(CONFIG)))
	@$(CARGO) build $(CARGO_MANIFEST) --workspace --all-targets --locked $(CARGO_PROFILE_FLAG)

.PHONY: core-test
core-test: ## Unit and property tests
	$(call say,Testing the core)
	@$(CARGO) test $(CARGO_MANIFEST) --workspace --locked $(CARGO_PROFILE_FLAG)

.PHONY: core-lint
core-lint: ## Format check and Clippy with warnings as errors
	$(call say,Checking Rust formatting)
	@$(CARGO) fmt $(CARGO_MANIFEST) --all -- --check
	$(call say,Running Clippy)
	@$(CARGO) clippy $(CARGO_MANIFEST) --workspace --all-targets --locked -- -D warnings

.PHONY: core-fmt
core-fmt:
	@$(CARGO) fmt $(CARGO_MANIFEST) --all

.PHONY: core-deny
core-deny: ## Licence check of every dependency
	$(call say,Checking dependency licences and bans and sources)
	@cd $(CORE) && $(CARGO) deny --locked --config $(ROOT)/deny.toml check bans licenses sources

.PHONY: core-audit
core-audit: ## Known-vulnerability check
	$(call say,Checking dependencies for known vulnerabilities)
	@cd $(CORE) && $(CARGO) audit --deny warnings

.PHONY: core-bench
core-bench: ## Planner benchmarks against the performance targets (FILES=100000)
	$(call say,Measuring the planner against SPEC §23)
	@CARGO="$(CARGO)" $(if $(FILES),FERRY_BENCH_FILES=$(FILES)) $(SCRIPTS)/engine/bench.sh

.PHONY: core-doc
core-doc: ## Builds the API documentation
	$(call say,Building API documentation)
	@RUSTDOCFLAGS="-D warnings" $(CARGO) doc $(CARGO_MANIFEST) --workspace --no-deps --locked
	@echo "Open $(CORE)/target/doc/ferry_ffi/index.html"

.PHONY: cli-build
cli-build: ## Builds the command-line tool
	$(call say,Building the ferry command-line tool ($(CONFIG)))
	@$(CARGO) build $(CARGO_MANIFEST) -p ferry-cli --locked $(CARGO_PROFILE_FLAG)
	@echo "Built $(CORE)/target/$(CONFIG)/ferry"

.PHONY: cli-install
cli-install: ## Installs the command-line tool on this machine
	@$(CARGO) install --path $(CORE)/crates/ferry-cli --locked

.PHONY: test-scenarios
test-scenarios: ## The long randomised sync run: SEED=n starts it at seed n; ONLY=n replays one history; COUNT=n or SECONDS=n sets its length
	$(call say,Checking the nine promises over generated histories)
	@CARGO="$(CARGO)" \
	 $(if $(SEED),FERRY_SCENARIO_BASE=$(SEED)) \
	 $(if $(ONLY),FERRY_SCENARIO_SEED=$(ONLY)) \
	 $(if $(COUNT),FERRY_SCENARIO_COUNT=$(COUNT)) \
	 $(if $(SECONDS),FERRY_SCENARIO_SECONDS=$(SECONDS)) \
	 $(if $(EXHAUSTIVE),FERRY_SCENARIO_EXHAUSTIVE=$(EXHAUSTIVE)) \
	 $(SCRIPTS)/engine/scenarios.sh

STORES_COMPOSE := docker compose -p ferry-stores -f $(SCRIPTS)/stores/compose.yml

.PHONY: stores-up
stores-up: ## Starts local S3, SMB and WebDAV servers in containers
	$(call say,Starting test stores)
	@$(STORES_COMPOSE) up -d --wait
	@$(SCRIPTS)/stores/describe.sh

.PHONY: stores-down
stores-down: ## Stops the test stores and deletes their data
	@$(STORES_COMPOSE) down --volumes --remove-orphans

.PHONY: test-stores
test-stores: ## Integration tests against those servers (BACKENDS="s3 webdav" for some)
	$(call say,Testing the storage backends against the test stores)
	@$(SCRIPTS)/stores/test.sh $(BACKENDS)

.PHONY: test-drive
test-drive: ## Google Drive tests against a test account, run by hand (see drive-login)
	@$(SCRIPTS)/drive/test.sh
