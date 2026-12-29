# The words a person reads: one plain word per thing (README, "Words Ferry uses").

##@ Words

.PHONY: words-check
words-check: ## Fails when a retired word is in the app's strings, the Help pages, README or the guides (the list: scripts/words/retired.tsv)
	@python3 $(SCRIPTS)/check-words.py $(ROOT)

# Part of docs-lint, and so of lint and check.
docs-lint: words-check
