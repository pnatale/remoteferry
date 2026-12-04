plugins {
    id("com.android.application") version "9.5.3" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.5.0" apply false
}

// Build outputs can live off a slow network share: RF_ANDROID_BUILD_DIR=/local/path
System.getenv("RF_ANDROID_BUILD_DIR")?.let { dir ->
    allprojects { layout.buildDirectory.set(file("$dir/${project.name}")) }
}
