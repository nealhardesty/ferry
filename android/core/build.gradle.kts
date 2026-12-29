import java.util.Properties

plugins {
    alias(libs.plugins.android.library)
}

val toolchain = rootProject.extra["toolchain"] as Properties

android {
    namespace = "com.roadwaffle.ferry.core"
    compileSdk {
        // "android-37.2"
        val (major, minor) =
            toolchain
                .getProperty(
                    "ANDROID_PLATFORM",
                ).removePrefix("android-")
                .split(".")
                .map(String::toInt)
        version = release(major) { minorApiLevel = minor }
    }
    buildToolsVersion = toolchain.getProperty("ANDROID_BUILD_TOOLS")
    defaultConfig {
        minSdk = toolchain.getProperty("ANDROID_MIN_SDK").toInt()
        consumerProguardFiles("consumer-rules.pro")
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // The generated bindings are not ours to correct.
    lint { ignoreWarnings = true }
}

dependencies {
    // The AAR carries JNA's own small native library for each architecture.
    api(libs.jna) { artifact { type = "aar" } }
    api(libs.coroutines.core)
}
