# The iPhone and iPad app (apple/). Arrives in phase 2.
# Every target here needs a Mac.

##@ iOS

.PHONY: ios-build
ios-build: ## Builds the app for the simulator
	$(need_mac)
	$(call pending,2,the iOS app (apple/Ferry.xcodeproj))

.PHONY: ios-run
ios-run: ## Boots a simulator, installs and launches the app (DEVICE=<name>)
	$(need_mac)
	$(call pending,2,the iOS app)

.PHONY: ios-test
ios-test: ## Unit and interface tests on a simulator
	$(need_mac)
	$(call pending,2,the iOS tests)

.PHONY: ios-lint
ios-lint: ## Swift format check
	$(call pending,2,the Swift format check)

.PHONY: ios-fmt
ios-fmt:
	$(call pending,2,Swift formatting)

.PHONY: ios-archive
ios-archive: ## Builds a signed release archive
	$(need_mac)
	$(call pending,2,the signed archive (manual signing in CI; automatic on a laptop))

.PHONY: ios-export
ios-export: ## Exports the archive as an installable package
	$(need_mac)
	$(call pending,2,the export step (apple/Config/ExportOptions.plist is already here))

.PHONY: ios-upload
ios-upload: ## Uploads the package to TestFlight
	$(need_mac)
	$(call pending,2,the TestFlight upload (xcrun altool with an App Store Connect API key))

.PHONY: ios-release
ios-release: ios-archive ios-export ios-upload ## ios-archive, ios-export, ios-upload
