# Ferry: every task in this repository is a target here.
#
# This file is deliberately thin and is not edited for day-to-day work.
# Targets live in mk/<area>.mk, one file per area, so several people (and
# agents) can add targets without touching the same file. See AGENTS.md.
#
#   make            lists every target
#   make doctor     says what this machine is missing
#   make setup      installs what can be installed without asking
#   make check      lint, then test: what CI runs on every change
#
# Written for GNU Make 3.81, the version macOS ships. Do not use features
# from later versions (.ONESHELL, .RECIPEPREFIX, $(file ...), .SHELLFLAGS).

.DEFAULT_GOAL := help
SHELL := /bin/bash
MAKEFLAGS += --no-builtin-rules --no-print-directory
.SUFFIXES:
.DELETE_ON_ERROR:

include mk/common.mk
# Listed in the order `make help` shows them. A new area file is picked up by
# the wildcard and shown last; add it to this list to place it.
AREAS := general core bindings ios android release repo
include $(foreach a,$(AREAS),mk/$(a).mk)
include $(filter-out mk/common.mk $(foreach a,$(AREAS),mk/$(a).mk),$(sort $(wildcard mk/*.mk)))
