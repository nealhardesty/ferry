# Git and GitHub (SPEC §11): the tests that need a real server, and the
# long form of the randomised one.

##@ Git

GIT_COMPOSE := docker compose -p ferry-git-stores -f $(SCRIPTS)/git/compose.yml

.PHONY: git-stores-up
git-stores-up: ## Starts a local git server (Gitea, HTTPS, its own certificate) in a container
	$(call say,Starting the git test server)
	@$(SCRIPTS)/git/up.sh

.PHONY: git-stores-down
git-stores-down: ## Stops the git test server and deletes its data
	@$(GIT_COMPOSE) down --volumes --remove-orphans

.PHONY: test-git
test-git: ## Tests git over HTTPS against that server: sign-in, certificate, sync
	@$(SCRIPTS)/git/test.sh

.PHONY: test-git-scenarios
test-git-scenarios: ## Two devices, random edits, syncs and kills, compared with git (SCENARIOS=20, SEED=<n> to repeat one)
	$(call say,Running $(or $(SCENARIOS),20) random scenarios)
	@FERRY_GIT_SCENARIOS=$(or $(SCENARIOS),20) $(if $(SEED),FERRY_GIT_SEED=$(SEED)) $(CARGO) test $(CARGO_MANIFEST) --locked -p ferry-git --test scenario -- --nocapture

.PHONY: test-git-names
test-git-names: ## Names beyond ASCII on x86_64 Android, in a container (SO=<libferry_ffi.so>: only whether that file is right)
	@$(SCRIPTS)/git/names.sh $(if $(SO),so $(SO))

.PHONY: test-git-live
test-git-live: ## One anonymous read of a small public GitHub repository
	$(call say,Cloning a public repository from GitHub without signing in)
	@$(CARGO) test $(CARGO_MANIFEST) --locked -p ferry-git --test live -- --include-ignored --nocapture
