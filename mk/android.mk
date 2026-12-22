# The Android app (android/). Arrives in phase 4.

##@ Android

.PHONY: android-build
android-build: ## Builds the debug APK
	$(call pending,4,the Android app (android/settings.gradle.kts))

.PHONY: android-run
android-run: ## Installs and launches on a device or emulator (DEVICE=<serial>)
	$(call pending,4,the Android app)

.PHONY: android-test
android-test: ## Unit tests
	$(call pending,4,the Android unit tests)

.PHONY: android-connected-test
android-connected-test: ## Tests on a device or emulator
	$(call pending,4,the Android device tests)

.PHONY: android-lint
android-lint: ## Kotlin format check and Android lint
	$(call pending,4,the Kotlin format check and Android lint)

.PHONY: android-fmt
android-fmt:
	$(call pending,4,Kotlin formatting)

.PHONY: android-release
android-release: ## Builds and signs the release APK into dist/ with its checksum
	$(call pending,4,the signed release APK (signature schemes v2 and v3))

.PHONY: android-verify
android-verify: ## Verifies the signature and 16 KB alignment of the release APK
	$(call pending,4,the APK signature and page-alignment check)
