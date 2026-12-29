import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

val toolchain = rootProject.extra["toolchain"] as Properties

// Written from VERSION by `make version-sync` (SPEC §24).
val version =
    Properties().apply {
        val file = rootProject.file("version.properties")
        check(file.isFile) { "android/version.properties is missing. Run make version-sync." }
        file.reader().use { load(it) }
    }

android {
    namespace = "com.roadwaffle.ferry"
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
    ndkVersion = toolchain.getProperty("ANDROID_NDK_VERSION")

    defaultConfig {
        applicationId = "com.roadwaffle.ferry"
        minSdk = toolchain.getProperty("ANDROID_MIN_SDK").toInt()
        targetSdk = toolchain.getProperty("ANDROID_TARGET_SDK").toInt()
        versionCode = version.getProperty("versionCode").toInt()
        versionName = version.getProperty("versionName")
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // JNA's AAR also has 32-bit libraries, which Ferry leaves out.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    buildTypes {
        debug {
            // Beside a released copy on one phone, and never in its way: a
            // debug build is signed with another key.
            applicationIdSuffix = ".debug"
        }
        // Unsigned here: `make android-release` signs it, so Gradle never has the key (SPEC §20.4).
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    lint {
        abortOnError = true
        warningsAsErrors = true
        // Newer versions are taken on purpose, not because one came out.
        disable += listOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion")
        // "%d renamed", "%d more": the words do not change with the number in
        // English, the one language Ferry has.
        disable += "PluralsCandidate"
    }
}

dependencies {
    implementation(project(":core"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.material3)
    implementation(libs.activity.compose)
    implementation(libs.androidx.core)
    implementation(libs.coroutines.android)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.lifecycle.viewmodel.compose)
    implementation(libs.navigation.compose)
    implementation(libs.serialization.json)
    implementation(libs.work.runtime)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.ui)
    debugImplementation(libs.compose.ui.tooling)
    debugImplementation(libs.compose.ui.test.manifest)

    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
    // The plain JAR carries JNA's native part for the machine the tests run on.
    testImplementation(libs.jna)

    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.uiautomator)
}

// The unit tests start the real core, built for this machine by
// `make bindings-kotlin`; `make android-test` says where it is.
val hostLibrary = providers.environmentVariable("FERRY_HOST_LIBRARY_DIR")
tasks.withType<Test>().configureEach {
    val dir = hostLibrary.orNull
    if (dir != null) {
        systemProperty("jna.library.path", dir)
        inputs.files(fileTree(dir) { include("libferry_ffi.*") }).withPropertyName("core")
    }
    doFirst { check(dir != null) { "Run the unit tests with make android-test: they need the core." } }
}
