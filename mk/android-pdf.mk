# Reading a PDF on Android (SPEC §22.10).

.PHONY: android-walk-pdf
android-walk-pdf: ## The PDF reader, in an emulator; Android 12 and Android 15 differ (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/pdf)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh pdf-walk $(APK)
