# Versioning and release (SPEC §24, ARCHITECTURE §12).
# A release is a tag. CI builds, signs and publishes from that tag; nothing
# is released from a laptop.

##@ Release

.PHONY: bump-patch
bump-patch: ## Raises the patch version, syncs it everywhere, updates the changelog and commits
	@$(SCRIPTS)/version.sh bump patch

.PHONY: bump-minor
bump-minor: ## Raises the minor version, syncs it everywhere, updates the changelog and commits
	@$(SCRIPTS)/version.sh bump minor

.PHONY: bump-major
bump-major: ## Raises the major version, syncs it everywhere, updates the changelog and commits
	@$(SCRIPTS)/version.sh bump major

.PHONY: bump-pre
bump-pre: ## Sets or raises a pre-release label (PRE=beta.1)
	@if [ -z "$(PRE)" ]; then echo "ferry: say which label, such as 'make bump-pre PRE=beta.1'" >&2; exit 2; fi
	@$(SCRIPTS)/version.sh pre "$(PRE)"

.PHONY: version-sync
version-sync: ## Writes the generated version files from VERSION
	@$(SCRIPTS)/version.sh sync

.PHONY: version-check
version-check: ## Checks that VERSION is valid and that every copy of it agrees
	@$(SCRIPTS)/version.sh check

.PHONY: changelog
changelog: ## Rewrites CHANGELOG.md from commit messages
	@$(SCRIPTS)/changelog.sh write

.PHONY: release-notes
release-notes: ## Prints the notes for the current version (used for the GitHub Release and TestFlight)
	@$(SCRIPTS)/changelog.sh notes

.PHONY: release
release: ## Checks the tree is clean, runs check, tags the commit and pushes the tag. CI does the rest
	@$(SCRIPTS)/release.sh tag

.PHONY: github-release
github-release: ## Creates the GitHub Release with the APK, checksum and notes. Called by CI
	@$(SCRIPTS)/release.sh github

.PHONY: tag-check
tag-check: ## Checks that a tag names the version in VERSION (TAG=v1.2.3). Called by CI
	@if [ "$(TAG)" != "v$(FERRY_VERSION)" ]; then \
		echo "ferry: tag '$(TAG)' does not match VERSION ($(FERRY_VERSION)). Tags are made by make release." >&2; exit 1; fi
	@echo "Tag $(TAG) matches VERSION."
