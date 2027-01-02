# Welcome, Diagnostics, the keyboard and the largest letters (SPEC §22)

.PHONY: android-walk-touches
android-walk-touches: ## Welcome, Diagnostics, the keyboard, a screen reader's names and the largest letters, in an emulator (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/touches)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh touches-walk $(APK)
