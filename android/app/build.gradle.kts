import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

// The upload key lives outside the repository. Gradle reads its properties
// from the file named by RF_KEYSTORE_PROPERTIES, else android/keystore.properties,
// else ~/RemoteFerry-keys/remoteferry-upload.properties:
//   storeFile=/absolute/path/to/upload.jks
//   storePassword=...
//   keyAlias=upload
//   keyPassword=...
val keystoreFile = listOfNotNull(
    System.getenv("RF_KEYSTORE_PROPERTIES")?.let { file(it) },
    rootProject.file("keystore.properties"),
    file("${System.getProperty("user.home")}/RemoteFerry-keys/remoteferry-upload.properties"),
).firstOrNull { it.exists() } ?: rootProject.file("keystore.properties")
val keystore = Properties().apply { if (keystoreFile.exists()) keystoreFile.inputStream().use { load(it) } }

android {
    namespace = "com.remoteferry.android"
    compileSdk = 37

    defaultConfig {
        applicationId = "com.remoteferry.android"
        minSdk = 26
        targetSdk = 36
        versionCode = 107
        versionName = "0.1.7"
        // The Rust core is built for these (see build-rust.sh): no 32-bit devices.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    signingConfigs {
        if (keystore.getProperty("storeFile") != null) {
            create("upload") {
                storeFile = file(keystore.getProperty("storeFile"))
                storePassword = keystore.getProperty("storePassword")
                keyAlias = keystore.getProperty("keyAlias")
                keyPassword = keystore.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("upload")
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

    packaging {
        jniLibs.useLegacyPackaging = false
    }
}

// The Rust core (crates/android): built by build-rust.sh into src/main/jniLibs
// before each build. -PskipRust uses the libraries already there.
val buildRust = tasks.register<Exec>("buildRust") {
    description = "Builds the Rust viewer core for Android"
    val release = gradle.startParameter.taskNames.any { it.contains("Release", ignoreCase = true) || it.contains("bundle", ignoreCase = true) }
    commandLine(rootProject.file("build-rust.sh").absolutePath, if (release) "release" else (findProperty("rustMode") ?: "release").toString())
    environment("ANDROID_HOME", androidComponents.sdkComponents.sdkDirectory.get().asFile.absolutePath)
    onlyIf { !project.hasProperty("skipRust") }
}
tasks.named("preBuild") { dependsOn(buildRust) }

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.08.00")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended:1.7.8")
    implementation("androidx.activity:activity-compose:1.12.4")
    implementation("androidx.core:core-ktx:1.18.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.10.0")
    debugImplementation("androidx.compose.ui:ui-tooling")
}
