##@ Android

.PHONY: android-walk-settings
android-walk-settings: ## Each setting changed on its screen and seen to act, in an emulator (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/settings)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh settings-walk $(APK)
