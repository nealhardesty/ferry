# Shared variables and helpers. Included first by the Makefile.
#
# Conventions for every mk/*.mk file:
#   * A target's description is the text after "## " on its rule line.
#     `make help` prints it. A target without one is private.
#   * A "##@ Title" line starts a group in `make help`.
#   * Options are variables: CONFIG, DEVICE, SEED, BUILD, PRE, STRICT.
#   * A target that cannot work yet calls $(call pending,...) and fails with
#     a message naming the phase. Aggregates (build, test, lint) skip such
#     parts loudly instead. Nothing is ever skipped silently.
#   * A target that needs a Mac starts with $(need_mac).

ROOT    := $(patsubst %/,%,$(dir $(abspath $(firstword $(MAKEFILE_LIST)))))
SCRIPTS := $(ROOT)/scripts
CORE    := $(ROOT)/core
APPLE   := $(ROOT)/apple
ANDROID := $(ROOT)/android
DIST    := $(ROOT)/dist

# ---- Options ---------------------------------------------------------------

# debug or release
CONFIG ?= debug
# Simulator or device name, for ios-run and android-run
DEVICE ?=
# Seed for randomised tests; empty means a fresh one, which is printed
SEED ?=
# Overrides the build number (default: the commit count)
BUILD ?=
# Pre-release label for bump-pre, such as beta.1
PRE ?=
# STRICT=1 makes doctor fail on tools that only later phases need
STRICT ?=

ifneq ($(filter-out debug release,$(CONFIG)),)
$(error CONFIG must be debug or release, not "$(CONFIG)")
endif

CARGO_PROFILE_FLAG := $(if $(filter release,$(CONFIG)),--release,)
CARGO := cargo
CARGO_MANIFEST := --manifest-path $(CORE)/Cargo.toml

# ---- Version ---------------------------------------------------------------
# VERSION is the only place the number is written by hand (SPEC §24).

FERRY_VERSION := $(strip $(shell cat $(ROOT)/VERSION 2>/dev/null))
FERRY_BUILD   := $(if $(BUILD),$(BUILD),$(shell $(SCRIPTS)/version.sh build-number 2>/dev/null))
FERRY_COMMIT  := $(shell git -C $(ROOT) rev-parse --short=7 HEAD 2>/dev/null || echo unknown)
export FERRY_BUILD FERRY_COMMIT

# ---- What exists yet -------------------------------------------------------
# The app projects arrive in later phases. Targets test these, never a phase
# number, so nothing here needs editing when a project lands.

# The iOS app is present when its XcodeGen spec is: Ferry.xcodeproj itself is
# generated from it and is not in git (ARCHITECTURE §11.2).
HAVE_IOS     := $(wildcard $(APPLE)/project.yml)
HAVE_ANDROID := $(wildcard $(ANDROID)/settings.gradle.kts)
HOST_OS      := $(shell uname -s)

# ---- Helpers ---------------------------------------------------------------

# $(call say,message): a visible step heading.
say = @printf '\033[1m==> %s\033[0m\n' "$(1)"

# $(call pending,phase,what): fail, saying when this arrives.
pending = @$(SCRIPTS)/pending.sh fail "$@" "$(1)" "$(2)"

# $(call skip,phase,what): say loudly that an aggregate is skipping a part.
skip = @$(SCRIPTS)/pending.sh skip "$@" "$(1)" "$(2)"

# First line of any recipe that needs macOS.
need_mac = @if [ "$(HOST_OS)" != "Darwin" ]; then \
	echo "ferry: 'make $@' needs a Mac (Xcode). This is $(HOST_OS)." >&2; exit 2; fi

# ---- Help ------------------------------------------------------------------

##@ General

.PHONY: help
help: ## Lists every target with its description
	@awk -f $(SCRIPTS)/help.awk $(MAKEFILE_LIST)
	@printf '\nOptions: CONFIG=debug|release  DEVICE=<name>  SEED=<n>  BUILD=<n>  PRE=<label>  STRICT=1\n'
	@printf 'Version: %s (build %s, %s)\n' "$(FERRY_VERSION)" "$(FERRY_BUILD)" "$(FERRY_COMMIT)"
