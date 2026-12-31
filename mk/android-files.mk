# Everyday work with files, and syncing from where one is, on Android (SPEC §17.1, §16.2).

.PHONY: android-walk-files android-walk-syncs
android-walk-files: ## Get Info, Duplicate, new files and zips, in an emulator (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/files)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh files-walk $(APK)

android-walk-syncs: ## One-tap sync, Preview Changes and a run's details, in an emulator; the last step needs `make stores-up` (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/syncs)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh syncs-walk $(APK)
