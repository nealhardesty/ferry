# The Android app (android/). Works on a Mac and on Linux.
#
# No target needs anything set in a shell profile: scripts/android/env.sh
# finds the JDK, the SDK and the NDK. `make android-setup` installs them.
#
#   DEVICE=<serial>     the device or emulator, when several are connected
#   CONFIG=release      android-build: the release build, unsigned
#   ONLY=<class>        android-connected-test: one test class
#   CARGO_JOBS=<n>      how many jobs cargo runs at once

##@ Android

ANDROID_SH := $(SCRIPTS)/android

# For android-verify and android-walk: another APK than the usual one
APK ?=
# Limits cargo when the machine is busy
CARGO_JOBS ?=
export CARGO_JOBS

.PHONY: android-setup
android-setup: ## Installs what the Android app needs: JDK, SDK packages, NDK, Rust targets, an emulator (safe to repeat)
	@$(ANDROID_SH)/setup.sh all

.PHONY: android-setup-build
android-setup-build: ## The same without the emulator: what a build machine or CI needs
	@$(ANDROID_SH)/setup.sh build

.PHONY: android-build
android-build: ## Builds the debug APK for both architectures (CONFIG=release: the release build, unsigned)
	@CONFIG=$(CONFIG) $(ANDROID_SH)/app.sh build

.PHONY: android-run
android-run: ## Installs and launches on a device or emulator (DEVICE=<serial>)
	@DEVICE="$(DEVICE)" $(ANDROID_SH)/app.sh run

.PHONY: android-emulator
android-emulator: ## Starts Ferry's emulator without a window and waits for it (WINDOW=1 shows it)
	@$(ANDROID_SH)/emulator.sh start

.PHONY: android-emulator-stop
android-emulator-stop: ## Shuts Ferry's emulator down
	@$(ANDROID_SH)/emulator.sh stop

.PHONY: android-screenshot
android-screenshot: ## Saves the device's screen (OUT=<file.png>)
	@DEVICE="$(DEVICE)" $(ANDROID_SH)/app.sh screenshot "$(or $(OUT),$(ANDROID)/build/screenshot.png)"

.PHONY: android-test
android-test: ## Unit tests on this machine, against the real core
	@$(ANDROID_SH)/app.sh test

.PHONY: android-connected-test
android-connected-test: ## Tests on a device or emulator (DEVICE=<serial> ONLY=<class>)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh connected-test

.PHONY: android-walk
android-walk: ## Everything Ferry does, on a fresh install in an emulator, against Samba (APK=<file> ONLY=<steps> LONG=1; needs stores-up)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" LONG="$(LONG)" $(ANDROID_SH)/app.sh walk $(APK)

.PHONY: android-walk-pdf-pages
android-walk-pdf-pages: ## Save or Print Pages of a PDF, on a fresh install in an emulator (DEVICE=<serial> APK=<file> ONLY=<steps>)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh pdf-pages-walk $(APK)

.PHONY: android-walk-editor
android-walk-editor: ## The text editor, on a fresh install in an emulator (DEVICE=<serial> APK=<debug file> ONLY=<steps>; "server" needs stores-up)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh editor-walk $(APK)

.PHONY: android-walk-syncs-more
android-walk-syncs-more: ## The preview, Don't Sync This, Unlock and Sync, vaults and moved folders in an emulator (DEVICE=<serial> APK=<file> ONLY=<steps>; uninstalls Ferry there)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh syncs-more-walk $(APK)

.PHONY: android-drive-walk
android-drive-walk: ## Google Drive on a fresh install in an emulator, against a stand-in for Google (DEVICE=<serial> FORM=unfolded APK=<debug file>)
	@DEVICE="$(DEVICE)" FORM="$(FORM)" $(ANDROID_SH)/app.sh drive-walk $(APK)

.PHONY: android-walk-files-more
android-walk-files-more: ## Names, paste, search, swipes, Favorites, destinations, sharing in and Transfers, on a fresh install in an emulator (DEVICE=<serial> APK=<file> ONLY=<steps>)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh files-more-walk $(APK)

.PHONY: android-walk-files-far
android-walk-files-far: ## Transfers over a network that fails, in from other apps, vaults, films, right to left and wide, in an emulator; needs `make stores-up` (DEVICE=<serial> APK=<file> ONLY=<steps>)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh files-far-walk $(APK)

.PHONY: android-walk-help
android-walk-help: ## Help in an emulator: every page, its search, its links, dark, large and wide (DEVICE=<serial> APK=<file> ONLY=<steps>; uninstalls Ferry there)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh help-walk $(APK)

.PHONY: android-walk-app-more
android-walk-app-more: ## The app itself in an emulator: right click, keys, running syncs, what other apps may ask (DEVICE=<serial> APK=<file> ONLY=<steps>; uninstalls Ferry there)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh app-more-walk $(APK)

.PHONY: android-help-changes
android-help-changes: ## Which Help pages changed on the iPhone since Android's were written from them (READ=<page>: says that one was read)
	@python3 $(ANDROID_SH)/help_changes.py $(ROOT) $(READ)

.PHONY: android-git-storage
android-git-storage: ## The git core's tests on an emulator's shared storage: saves and ended processes meanwhile (ONLY="race kills" ROUNDS=<n> PRIVATE=1)
	@DEVICE="$(DEVICE)" ROUNDS="$(ROUNDS)" PRIVATE="$(PRIVATE)" $(ANDROID_SH)/git-storage.sh $(ONLY)

.PHONY: android-lint
android-lint: ## Kotlin format check and Android lint
	@$(ANDROID_SH)/app.sh lint

.PHONY: android-fmt
android-fmt: ## Formats the Kotlin sources
	@$(ANDROID_SH)/app.sh fmt

.PHONY: android-key
android-key: ## Makes the release key outside the repository, once; only the owner runs this
	@$(ANDROID_SH)/key.sh

.PHONY: android-release
android-release: ## Builds and signs the release APK into dist/ with its checksum (needs the release key)
	@$(ANDROID_SH)/app.sh release

.PHONY: android-verify
android-verify: ## Verifies the signature and 16 KB alignment of the release APK (APK=<file>, UNSIGNED=1)
	@UNSIGNED="$(UNSIGNED)" $(ANDROID_SH)/app.sh verify $(APK)

# For android-publish. COMMIT: what to release. DRY=1: everything but the tag
# and GitHub. WALK=1: also walk the APK in the running emulator. PUBLISH=1:
# publish at once; without it the release is a draft. TAG_SUFFIX=2: another
# build of the same version, tagged apk-v<version>-2.
COMMIT ?= HEAD
DRY ?=
WALK ?=
PUBLISH ?=
TAG_SUFFIX ?=

.PHONY: android-publish
android-publish: ## Releases the APK of a pushed commit on GitHub, as a draft (DRY=1 WALK=1 PUBLISH=1 COMMIT=<commit>)
	@DEVICE="$(DEVICE)" DRY="$(DRY)" WALK="$(WALK)" PUBLISH="$(PUBLISH)" TAG_SUFFIX="$(TAG_SUFFIX)" \
		$(ANDROID_SH)/publish.sh "$(COMMIT)"
