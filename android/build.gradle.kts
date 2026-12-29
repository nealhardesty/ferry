import java.util.Properties

plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.android.library) apply false
    alias(libs.plugins.kotlin.compose) apply false
    alias(libs.plugins.kotlin.serialization) apply false
}

// The SDK, NDK and build tools versions, from the one place they are written.
val toolchain =
    Properties().apply {
        providers
            .fileContents(layout.projectDirectory.file("../scripts/toolchain.env"))
            .asText
            .get()
            .reader()
            .use { load(it) }
    }
extra["toolchain"] = toolchain

// ---- Formatting: ktlint, run as the plain program it is ---------------------
val ktlint =
    configurations.create("ktlint") {
        // ktlint is published as one jar and as many: the one with everything in it.
        attributes { attribute(Bundling.BUNDLING_ATTRIBUTE, objects.named(Bundling.SHADOWED)) }
    }

dependencies {
    "ktlint"(libs.ktlint.cli)
}

val kotlinFiles = listOf("**/*.kt", "**/*.kts", "!**/build/**", "!core/src/main/java/uniffi/**")

fun registerKtlint(
    name: String,
    what: String,
    vararg options: String,
) = tasks.register<JavaExec>(name) {
    description = what
    group = "verification"
    classpath = ktlint
    mainClass = "com.pinterest.ktlint.Main"
    // ktlint's formatter reaches into the JDK's own classes.
    jvmArgs("--add-opens=java.base/java.lang=ALL-UNNAMED")
    args(options.toList() + kotlinFiles)
}

registerKtlint("ktlintCheck", "Checks the Kotlin formatting", "--relative")
registerKtlint("ktlintFormat", "Formats the Kotlin sources", "--relative", "--format")
