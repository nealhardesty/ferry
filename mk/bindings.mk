# UniFFI bindings and the native libraries the apps link.
# Everything these targets write is generated and never committed.
#
# The work is in scripts/bindings/apple.sh, which is incremental: cargo
# rebuilds only what changed, and the files Xcode watches are rewritten only
# when their content differs.

##@ Bindings

# Which slices `make xcframework` builds: all, sim or device. The ios-*
# targets set this to the one they are about to link.
IOS_SLICES ?= all

.PHONY: bindings-swift
bindings-swift: ## Generates the Swift sources and headers with UniFFI
	@CONFIG=$(CONFIG) $(SCRIPTS)/bindings/apple.sh bindings

.PHONY: bindings-kotlin
bindings-kotlin: ## Generates the Kotlin sources
	$(call pending,4,Kotlin bindings (the UniFFI surface in ferry-ffi))

.PHONY: xcframework
xcframework: ## Builds the core for device and simulator and assembles the framework and its Swift package (CONFIG= IOS_SLICES=all|sim|device)
	$(need_mac)
	@CONFIG=$(CONFIG) IOS_SLICES=$(IOS_SLICES) $(SCRIPTS)/bindings/apple.sh xcframework

.PHONY: android-libs
android-libs: ## Builds the core for each Android architecture into jniLibs
	$(call pending,4,the Android native libraries (cargo-ndk; arm64-v8a and x86_64; 16 KB aligned))
