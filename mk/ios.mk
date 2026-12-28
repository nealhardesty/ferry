# The iPhone and iPad app (apple/). Every target that builds needs a Mac.
#
# The Xcode project is generated from apple/project.yml (ARCHITECTURE §11.2),
# and the core arrives as the generated package apple/FerryCore. Both are
# made on demand: `make ios-build` on a clean checkout does everything.
#
#   DEVICE=<name>    a simulator by name; "generic" builds for a device, unsigned
#   CONFIG=release   an optimised build
#   VERBOSE=1        xcodebuild's full output

##@ iOS

IOS := $(SCRIPTS)/ios

# xcodebuild's full output
VERBOSE ?=
# UNSIGNED=1 archives without signing
UNSIGNED ?=
# For ios-screenshot
SCREEN ?= about
OUT ?=
# For ios-test: one test target or one test
ONLY ?=
# For ios-test: a folder the interface tests also save their pictures in
SHOTS ?=
TIMES ?=
# For ios-test and ios-test-plan: how many simulators share the tests
SHARDS ?= 1
# For ios-test-shard: which one, from 1
SHARD ?=

# The slice of the core a target links: the simulator's, unless it builds
# for a device.
IOS_APP_SLICE := $(if $(filter generic,$(DEVICE)),device,sim)

.PHONY: ios-assets
ios-assets: ## Renders the app icon and the launch mark from docs/design/icon.svg into the asset catalogue
	@$(IOS)/assets.sh

.PHONY: ios-notices
ios-notices: ## Writes the licence notices of the core's crates for the app's Acknowledgements screen (cargo-about)
	@$(IOS)/notices.sh

.PHONY: ios-project
ios-project: ## Generates apple/Ferry.xcodeproj from apple/project.yml with XcodeGen
	$(need_mac)
	@if [ ! -f $(APPLE)/FerryCore/Package.swift ]; then $(MAKE) xcframework IOS_SLICES=$(IOS_APP_SLICE); fi
	@$(IOS)/project.sh

# What every target that calls xcodebuild runs first.
.PHONY: ios-prepare
ios-prepare: ## Builds the core for the slice about to be linked and generates the project: what ios-build and ios-test run first
	$(need_mac)
	@$(MAKE) xcframework IOS_SLICES=$(IOS_APP_SLICE)
	@$(IOS)/project.sh

.PHONY: ios-build
ios-build: ios-prepare ## Builds the app for the simulator (DEVICE=<name>; DEVICE=generic for a device and unsigned)
	@CONFIG=$(CONFIG) DEVICE="$(DEVICE)" VERBOSE=$(VERBOSE) $(IOS)/app.sh build

.PHONY: ios-run
ios-run: ios-prepare ## Boots a simulator, installs and launches the app (DEVICE=<name>)
	@CONFIG=$(CONFIG) DEVICE="$(DEVICE)" VERBOSE=$(VERBOSE) $(IOS)/app.sh run

.PHONY: ios-test
ios-test: ios-prepare ## Unit and interface tests on a simulator (ONLY=FerryTests or FerryUITests/SmokeTests/<test> or several with commas; TIMES=<n> runs each n times; SHOTS=<folder> keeps the pictures; SHARDS=2 divides them between two simulators at once, the most a Mac with 24 GB bears)
	@SHARDS="$(SHARDS)" DEVICE="$(DEVICE)" ONLY="$(ONLY)" TIMES="$(TIMES)" SHOTS="$(SHOTS)" VERBOSE=$(VERBOSE) $(IOS)/app.sh test

# The same work in steps, for CI, where each shard has a Mac of its own.
.PHONY: ios-test-plan
ios-test-plan: ios-prepare ## Builds the tests, divides them into SHARDS=<n> and packs them for other machines (CI)
	@SHARDS="$(SHARDS)" DEVICE="$(DEVICE)" ONLY="$(ONLY)" VERBOSE=$(VERBOSE) $(IOS)/shards.sh plan

.PHONY: ios-test-shard
ios-test-shard: ## Runs one shard of the plan, SHARD=<k> (CI)
	$(need_mac)
	@DEVICE="$(DEVICE)" TIMES="$(TIMES)" SHOTS="$(SHOTS)" $(IOS)/shards.sh shard "$(SHARD)"

.PHONY: ios-test-merge
ios-test-merge: ## Adds the shards' reports up; fails unless every listed test ran exactly once and none failed (CI)
	@ONLY="$(ONLY)" TIMES="$(TIMES)" $(IOS)/shards.sh merge

.PHONY: ios-test-durations
ios-test-durations: ## Keeps the class durations of the last whole sharded run, by which later runs are divided
	@$(IOS)/shards.sh durations

.PHONY: ios-screenshot
ios-screenshot: ios-build ## Saves a picture of a screen from the simulator (SCREEN=about|settings|diagnostics OUT=<path>)
	@CONFIG=$(CONFIG) DEVICE="$(DEVICE)" SCREEN="$(SCREEN)" OUT="$(OUT)" $(IOS)/app.sh screenshot

.PHONY: ios-lint
ios-lint: ## Swift format check; no team ID or signing identity in the project; plists and strings parse
	@$(IOS)/lint.sh check

.PHONY: ios-fmt
ios-fmt: ## Rewrites the Swift sources in place with swift-format
	@$(IOS)/lint.sh format

.PHONY: ios-client-link-check
ios-client-link-check: ## Reads back the QR codes docs/guides/google-client-link.html draws for a Google client ID (needs Node)
	@$(IOS)/client-link-check.sh

.PHONY: ios-strings
ios-strings: ios-build ## Brings the string catalogue in step with the text in the source
	@python3 $(IOS)/strings.py sync

.PHONY: ios-strings-check
ios-strings-check: ios-build ## Fails if the string catalogue is out of step with the source
	@python3 $(IOS)/strings.py verify

.PHONY: ios-release-check
ios-release-check: ## Builds the release configuration for a device, unsigned, and checks it is fit for TestFlight
	@$(MAKE) ios-build DEVICE=generic CONFIG=release
	@$(IOS)/release-check.sh

.PHONY: ios-audit
ios-audit: ios-prepare ## The system's accessibility audit over the main screens, at the default and the largest text size
	@DEVICE="$(DEVICE)" ONLY="FerryUITests/AccessibilityAuditTests" SHOTS="$(SHOTS)" VERBOSE=$(VERBOSE) $(IOS)/app.sh test

# ---- Release (ARCHITECTURE §12.2) -------------------------------------------
# Signing is Xcode's automatic signing, authorised by an App Store Connect
# API key: the same on a laptop and in CI. scripts/ios/release.sh names the
# exact variable or file that is missing when it cannot go on.

.PHONY: ios-archive
ios-archive: ## Builds a signed release archive (UNSIGNED=1 to prove the build without credentials)
	$(need_mac)
	@$(MAKE) xcframework CONFIG=release IOS_SLICES=device
	@$(IOS)/project.sh
	@UNSIGNED=$(UNSIGNED) VERBOSE=$(VERBOSE) $(IOS)/release.sh archive

.PHONY: ios-export
ios-export: ## Exports the archive as an installable package
	$(need_mac)
	@VERBOSE=$(VERBOSE) $(IOS)/release.sh export

.PHONY: ios-validate
ios-validate: ## Asks App Store Connect whether it would accept the package; uploads nothing
	$(need_mac)
	@$(IOS)/release.sh validate

.PHONY: ios-upload
ios-upload: ## Uploads the package to TestFlight
	$(need_mac)
	@$(IOS)/release.sh upload

.PHONY: ios-status
ios-status: ## Lists the latest builds App Store Connect holds and how far Apple has processed each
	$(need_mac)
	@$(IOS)/release.sh status

.PHONY: ios-release
ios-release: ## ios-archive, ios-export, ios-upload
	@$(MAKE) ios-archive
	@$(MAKE) ios-export
	@$(MAKE) ios-upload
