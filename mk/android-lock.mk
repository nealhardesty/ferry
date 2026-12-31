# App Lock on Android (SPEC §14.3).

.PHONY: android-walk-lock
android-walk-lock: ## App Lock and Ferry's own PIN, in an emulator, which gets a screen lock and loses it again (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/lock)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh lock-walk $(APK)
