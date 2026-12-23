# General targets: the ones a person types every day.
# Aggregates run every part that exists on this machine and name every part
# they skip.

##@ General

.PHONY: doctor
doctor: ## Checks the toolchain and reports what is missing (STRICT=1 fails on later-phase tools too)
	@STRICT=$(STRICT) $(SCRIPTS)/doctor.sh

.PHONY: setup
setup: ## Installs the Rust toolchain, targets, cargo tools and linters; reports what it cannot install
	@$(SCRIPTS)/setup.sh all

.PHONY: setup-core
setup-core: ## Installs only what the core needs: toolchain and cargo tools (what CI's Linux job uses)
	@$(SCRIPTS)/setup.sh core

.PHONY: build
build: core-build cli-build ## Builds the core, the command-line tool and both apps in debug
ifneq ($(HAVE_IOS),)
ifeq ($(HOST_OS),Darwin)
	@$(MAKE) ios-build
else
	$(call skip,2,the iOS app needs a Mac)
endif
else
	$(call skip,2,the iOS app (apple/Ferry.xcodeproj does not exist yet))
endif
ifneq ($(HAVE_ANDROID),)
	@$(MAKE) android-build
else
	$(call skip,4,the Android app (android/settings.gradle.kts does not exist yet))
endif

.PHONY: test
test: core-test ## Runs every test suite that works on this machine
ifneq ($(HAVE_IOS),)
ifeq ($(HOST_OS),Darwin)
	@$(MAKE) ios-test
else
	$(call skip,2,iOS tests need a Mac)
endif
else
	$(call skip,2,iOS tests (no app project yet))
endif
ifneq ($(HAVE_ANDROID),)
	@$(MAKE) android-test
else
	$(call skip,4,Android tests (no app project yet))
endif

.PHONY: lint
lint: version-check core-lint cli-lint scripts-lint docs-lint ## Runs every formatter check and linter
ifneq ($(HAVE_IOS),)
	@$(MAKE) ios-lint
else
	$(call skip,2,Swift lint (no app project yet))
endif
ifneq ($(HAVE_ANDROID),)
	@$(MAKE) android-lint
else
	$(call skip,4,Kotlin lint (no app project yet))
endif

.PHONY: fmt
fmt: core-fmt ## Formats all Rust, Swift and Kotlin
ifneq ($(HAVE_IOS),)
	@$(MAKE) ios-fmt
endif
ifneq ($(HAVE_ANDROID),)
	@$(MAKE) android-fmt
endif

.PHONY: check
check: lint test ## lint then test. This is what CI runs on every change

.PHONY: clean
clean: ## Removes all build outputs and generated files
	$(call say,Removing build outputs and generated files)
	@rm -rf $(CORE)/target $(DIST)
	@rm -rf $(APPLE)/FerryCore $(APPLE)/build $(APPLE)/Config/Version.xcconfig
	@rm -rf $(ANDROID)/version.properties $(ANDROID)/core/src/main/java/uniffi \
		$(ANDROID)/app/src/main/jniLibs $(ANDROID)/build $(ANDROID)/app/build $(ANDROID)/core/build

.PHONY: version
version: ## Prints the version, build number and commit
	@$(SCRIPTS)/version.sh show

.PHONY: ci-plan
ci-plan: ## Prints which parts of the tree exist, as key=value lines for CI to read
	@echo "ios=$(if $(HAVE_IOS),true,false)"
	@echo "ios_xcode=$(shell . $(SCRIPTS)/toolchain.env && echo $$IOS_CI_XCODE)"
	@echo "android=$(if $(HAVE_ANDROID),true,false)"
	@echo "scenarios=$(if $(wildcard $(CORE)/crates/ferry-engine/tests/scenarios.rs),true,false)"
	@echo "stores=$(if $(wildcard $(addprefix $(CORE)/crates/ferry-store/tests/,s3.rs webdav.rs smb.rs)),true,false)"
	@echo "version=$(FERRY_VERSION)"
	@echo "prerelease=$(if $(findstring -,$(FERRY_VERSION)),true,false)"
