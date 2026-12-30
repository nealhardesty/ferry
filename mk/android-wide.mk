# The Android app on an unfolded phone and a tablet (SPEC §16.1), in a folding emulator of its own.

##@ Android, wide

.PHONY: android-foldable
android-foldable: ## Starts a folding phone in the emulator, beside the other one, and waits for it
	@$(ANDROID_SH)/foldable.sh start

.PHONY: android-foldable-stop
android-foldable-stop: ## Shuts the folding phone down
	@$(ANDROID_SH)/foldable.sh stop

.PHONY: android-walk-wide
android-walk-wide: ## The sidebar, and folding, turning and resizing, in the folding emulator (APK=<file>; pictures in android/build/wide)
	@$(ANDROID_SH)/foldable.sh walk $(APK)

.PHONY: android-walk-panes
android-walk-panes: ## Two panes, on a phone's screen and a tablet's, in an emulator (APK=<file>; pictures in android/build/panes)
	@DEVICE="$(DEVICE)" $(ANDROID_SH)/app.sh panes-walk $(APK)
