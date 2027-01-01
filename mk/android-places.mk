# Locations and connections on Android: found servers, certificates, SD cards, removing (SPEC §16.2, §20.2).

.PHONY: android-walk-places
android-walk-places: ## Found servers, certificates, an SD card pulled out, removing, in an emulator; needs `make stores-up` (DEVICE=<serial> APK=<file> ONLY=<steps>; pictures in android/build/places)
	@DEVICE="$(DEVICE)" ONLY="$(ONLY)" $(ANDROID_SH)/app.sh places-walk $(APK)
