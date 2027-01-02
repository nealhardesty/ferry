# What people download to have `ferry` on a computer: packages, the script
# that installs them, and the Homebrew formula (ARCHITECTURE §12.5). Nothing
# here publishes anything, or installs anything on this machine.

##@ Packages of the command-line tool

PACKAGE_MAKE := CARGO_BUILD_JOBS="$(CARGO_BUILD_JOBS)" $(SCRIPTS)/cli/package.sh

.PHONY: cli-package
cli-package: ## Builds the packages for Mac and Linux, both processors, into dist/cli (ONLY="linux-arm64 …" for some; Linux needs Docker)
	@$(PACKAGE_MAKE) build $(ONLY)
	@$(if $(ONLY),echo "For the checksums and the formula: make cli-package-sums",$(PACKAGE_MAKE) checksums)

.PHONY: cli-package-sums
cli-package-sums: ## Writes the checksums, the install script and the Homebrew formula beside the four packages
	@$(PACKAGE_MAKE) checksums

.PHONY: cli-package-check
cli-package-check: ## Installs the packages in empty systems and checks that each can do everything (STORES=1 also syncs to `make stores-up`)
	$(call say,Checking the packages of the command-line tool)
	@STORES="$(STORES)" $(SCRIPTS)/cli/try.sh packages

.PHONY: cli-formula-check
cli-formula-check: ## Installs, tests and removes the Homebrew formula in a container with Homebrew
	$(call say,Checking the Homebrew formula in a container)
	@$(SCRIPTS)/cli/try.sh formula
