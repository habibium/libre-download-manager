plugins {
    alias(libs.plugins.android.application) apply false
    // Only sets the version of the Kotlin support that is built into the Android plugin.
    alias(libs.plugins.kotlin.android) apply false
    alias(libs.plugins.kotlin.compose) apply false
}
