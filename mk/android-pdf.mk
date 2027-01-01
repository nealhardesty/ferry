# Reading a PDF on Android (SPEC §22.10).

.PHONY: android-walk-pdf
android-walk-pdf: ## The PDF reader, in an emulator; Android 12 and Android 15 differ (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/pdf)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh pdf-walk $(APK)

.PHONY: android-walk-pdf-words
android-walk-pdf-words: ## The words of a PDF: search, selecting, Show as Text, Read Aloud, in an emulator (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/pdf_words)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh pdf-words-walk $(APK)
