# Checks on the repository itself: scripts, workflows and documents.

##@ Repository

.PHONY: scripts-lint
scripts-lint: ## Lints the shell scripts and the CI workflows
	@$(SCRIPTS)/lint-scripts.sh

.PHONY: docs-lint
docs-lint: ## Checks every link and section reference in the Markdown documents
	@python3 $(SCRIPTS)/check-docs.py $(ROOT)

.PHONY: secrets-check
secrets-check: ## Refuses files that must never be committed: keys, keystores, signing settings
	@$(SCRIPTS)/secrets-check.sh

.PHONY: hooks
hooks: ## Installs the git hooks: commit messages are checked against Conventional Commits
	@git -C $(ROOT) config core.hooksPath scripts/hooks
	@echo "Git hooks now come from scripts/hooks (undo: git config --unset core.hooksPath)."

.PHONY: ci-report-failure
ci-report-failure: ## Opens or updates a GitHub issue about a failed scheduled run (TITLE= DETAIL=). Called by CI
	@$(SCRIPTS)/ci-issue.sh "$(TITLE)" "$(DETAIL)"

.PHONY: icon
icon: ## Renders the app icon from docs/design/icon.svg into dist/icon/
	@$(SCRIPTS)/icon.sh
