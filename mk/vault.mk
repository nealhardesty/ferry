# Cryptomator vaults: the crate's tests, the fixtures made by the official
# tool, and the check of Ferry-written vaults against it (SPEC §10,
# ARCHITECTURE §13.3).
#
# The official command-line tool (github.com/cryptomator/cli) is never in
# the repository. Download a release, check it against the published
# checksum and signature, and point CRYPTOMATOR_CLI at its executable:
#   make vault-official CRYPTOMATOR_CLI=/path/to/cryptomator-cli.app/Contents/MacOS/cryptomator-cli

##@ Vault

VAULT_FIXTURES := $(CORE)/fixtures/vaults

.PHONY: vault-test
vault-test: ## The vault crate's tests, reading the official fixtures
	$(call say,Testing ferry-vault)
	@$(CARGO) test $(CARGO_MANIFEST) -p ferry-vault --locked $(CARGO_PROFILE_FLAG)

.PHONY: vault-official
vault-official: ## The official tool reads vaults Ferry wrote (needs CRYPTOMATOR_CLI)
	@test -n "$(CRYPTOMATOR_CLI)" || { echo "vault-official: set CRYPTOMATOR_CLI to the official cryptomator-cli executable (see mk/vault.mk)"; exit 1; }
	$(call say,Checking vaults written by Ferry with the official Cryptomator tool)
	@CRYPTOMATOR_CLI="$(CRYPTOMATOR_CLI)" $(CARGO) test $(CARGO_MANIFEST) -p ferry-vault --locked --test official_tool -- --ignored --nocapture --test-threads=1

.PHONY: vault-fixtures
vault-fixtures: ## Makes the fixture vaults again with the official tool (needs CRYPTOMATOR_CLI)
	@test -n "$(CRYPTOMATOR_CLI)" || { echo "vault-fixtures: set CRYPTOMATOR_CLI to the official cryptomator-cli executable (see mk/vault.mk)"; exit 1; }
	$(call say,Making the fixture vaults with the official Cryptomator tool)
	@CRYPTOMATOR_CLI="$(CRYPTOMATOR_CLI)" bash $(VAULT_FIXTURES)/make-official.sh
