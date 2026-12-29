# Handing a published Android release to testers (SPEC §20.4).

##@ Testers

.PHONY: android-testers
android-testers: ## Sends a published APK to the testers by Firebase App Distribution (V=0.7.0, default the newest; DRY=1 sends nothing)
	@DRY="$(DRY)" $(SCRIPTS)/android/testers.sh $(V)

.PHONY: android-testers-sign-in
android-testers-sign-in: ## Signs this computer in to Firebase, once, in the browser
	@$(SCRIPTS)/android/testers.sh sign-in
