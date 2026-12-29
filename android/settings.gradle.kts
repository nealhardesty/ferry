// The Android app. Built through make (make android-build), which first makes
// the core's native libraries, the Kotlin bindings and version.properties.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "Ferry"
include(":app", ":core")
