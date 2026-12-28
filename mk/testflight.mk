# One command from a version number to a build on TestFlight, from this Mac.
# The tag-and-CI release (mk/release.mk) cannot yet sign the two extensions
# (ROADMAP V-30), so builds for testers are made here with the account Xcode
# is signed in to.

##@ TestFlight

# BUMP=patch|minor|major raises the version first; BUMP=none (the default)
# uploads the version as it is under a new build number.
BUMP ?= none

.PHONY: testflight
testflight: ## Version (BUMP=patch|minor|major), release check, signed archive, validate, upload, status
	@if [ -n "$$(git status --porcelain)" ]; then \
		echo "ferry: testflight: the tree has uncommitted changes. Commit them first: the build number is the commit count." >&2; exit 1; fi
	@case "$(BUMP)" in \
		none) ;; \
		patch|minor|major) $(MAKE) bump-$(BUMP) ;; \
		*) echo "ferry: testflight: BUMP must be none, patch, minor or major, not '$(BUMP)'." >&2; exit 1 ;; \
	esac
	@$(MAKE) ios-release-check
	@IOS_SIGNING=$${IOS_SIGNING:-account} $(MAKE) ios-archive
	@IOS_SIGNING=$${IOS_SIGNING:-account} $(MAKE) ios-export
	@$(MAKE) ios-validate
	@$(MAKE) ios-upload
	@echo "Uploaded. Apple takes a few minutes to process a build; make ios-status shows when it is VALID."
	@$(MAKE) ios-status
