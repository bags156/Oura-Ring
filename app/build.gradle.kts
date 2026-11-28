plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// version.txt is the app's version. Changing it publishes a release
// (.github/workflows/release.yml).
val appVersion: String = rootProject.file("version.txt").readText().trim()

/** "1.2.3" -> 10203, so a newer tag always installs over an older one. */
fun versionCodeOf(version: String): Int {
    val parts = version.split(".").map { it.toInt() }
    require(parts.size == 3 && parts.all { it in 0..99 }) { "Version must look like 1.2.3, got $version" }
    return parts[0] * 10000 + parts[1] * 100 + parts[2]
}

android {
    namespace = "io.github.bags156.oura"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.github.bags156.oura"
        minSdk = 26
        targetSdk = 36
        versionCode = versionCodeOf(appVersion)
        versionName = appVersion
        ndk {
            // The Rust core is built for 64-bit ARM phones (scripts/build-rust.sh); the
            // screenshot workflow adds x86_64 for the emulator with -Pabis=arm64-v8a,x86_64.
            abiFilters += ((project.findProperty("abis") as String?)?.split(",") ?: listOf("arm64-v8a"))
        }
    }

    // The signing key is deliberately public and committed (signing/README.md explains the
    // trade-off). Every build, debug or release, from any machine, is signed the same way, so any
    // build installs over any other.
    signingConfigs {
        create("open") {
            storeFile = rootProject.file("signing/public-release.p12")
            storeType = "pkcs12"
            storePassword = "android"
            keyAlias = "ouraring"
            keyPassword = "android"
        }
    }

    buildTypes {
        debug {
            signingConfig = signingConfigs.getByName("open")
        }
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("open")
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

    // Outputs of scripts/build-rust.sh: the Rust core and its generated Kotlin bindings.
    sourceSets["main"].jniLibs.srcDir(layout.buildDirectory.dir("rustJniLibs"))
    sourceSets["main"].java.srcDir(layout.buildDirectory.dir("generated/uniffi"))

    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
    }

    lint {
        abortOnError = false
        checkReleaseBuilds = false
        textReport = true
        textOutput = file("build/reports/lint-results.txt")
        disable += listOf("MissingTranslation", "ObsoleteSdkInt")
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        optIn.add("kotlin.ExperimentalUnsignedTypes")
    }
}

// Builds the Rust core + bindings before compiling, unless CI already did
// (-PskipRust) or you build it yourself with scripts/build-rust.sh.
val buildRust by tasks.registering(Exec::class) {
    description = "Build the Rust core for Android and generate its Kotlin bindings"
    workingDir = rootProject.projectDir
    commandLine("bash", "scripts/build-rust.sh")
    onlyIf { !project.hasProperty("skipRust") }
}
tasks.named("preBuild") { dependsOn(buildRust) }

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.12.00")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")

    implementation("androidx.core:core-ktx:1.16.0")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.9.1")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.9.1")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.9.1")
    implementation("androidx.work:work-runtime-ktx:2.10.1")
    implementation("androidx.health.connect:connect-client:1.1.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    // UniFFI's Kotlin bindings call the Rust library through JNA.
    implementation("net.java.dev.jna:jna:5.17.0@aar")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}
