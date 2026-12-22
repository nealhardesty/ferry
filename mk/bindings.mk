# UniFFI bindings and the native libraries the apps link.
# Everything these targets write is generated and never committed.

##@ Bindings

.PHONY: bindings-swift
bindings-swift: ## Generates the Swift sources and headers with UniFFI
	$(call pending,1,Swift bindings (the UniFFI surface in ferry-ffi; first exercised by spike V-02))

.PHONY: bindings-kotlin
bindings-kotlin: ## Generates the Kotlin sources
	$(call pending,4,Kotlin bindings (the UniFFI surface in ferry-ffi))

.PHONY: xcframework
xcframework: ## Builds the core for device and simulator and assembles the framework and its Swift package
	$(need_mac)
	$(call pending,2,the XCFramework and the FerryCore Swift package)

.PHONY: android-libs
android-libs: ## Builds the core for each Android architecture into jniLibs
	$(call pending,4,the Android native libraries (cargo-ndk; arm64-v8a and x86_64; 16 KB aligned))
