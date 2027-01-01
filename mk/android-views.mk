# The Tree view, slideshows, links, and what other apps may ask, on Android (SPEC §17.4, §21.2, §21.3).

.PHONY: android-walk-views
android-walk-views: ## The Tree view, both slideshows, links, the icon's shortcuts and automation, in an emulator (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/views)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh views-walk $(APK)
