plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "com.zeyanlin.mfa"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }

    defaultConfig {
        applicationId = "com.zeyanlin.mfa"
        minSdk = 29      // Android 10: Keystore StrongBox, scoped storage, SAF
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    // No cloud backup: the vault key is in the Keystore and cannot leave the
    // device, so a backed-up vault file would be unreadable anyway. Moving
    // device goes through the encrypted backup file or a sync target.
    //
    // (Also set in the manifest; both are needed.)

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        compose = true
    }

    sourceSets {
        getByName("main") {
            // Where ./scripts/build-android.sh puts the core.
            jniLibs.directories += setOf("src/main/jniLibs", "../../build/android/jniLibs")
            // And the generated Kotlin bindings.
            kotlin.directories += "../../build/android/kotlin"
        }
    }

    packaging {
        resources.excludes += setOf("META-INF/AL2.0", "META-INF/LGPL2.1")
    }

    testOptions {
        unitTests {
            isIncludeAndroidResources = true
            // The core for this machine: cargo build -p mfa-ffi --lib
            all { it.systemProperty("jna.library.path", rootDir.resolve("../target/debug").path) }
        }
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.appcompat)
    implementation(libs.androidx.documentfile)
    implementation(libs.androidx.biometric)
    implementation(libs.androidx.credentials)

    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.material3)
    implementation(libs.compose.material.icons)

    implementation(libs.camera.core)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.zxing.core)

    implementation(libs.okhttp)

    // The @aar classifier matters: the plain jar has no Android native libs
    // and the generated bindings fail to load at runtime with it.
    implementation(variantOf(libs.jna) { artifactType("aar") })

    // The cross-language conformance suite: see
    // conformance/vectors/sync-provider.json.
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)

    // The tests that open a real vault or tap a real dialog. JNA again, as the
    // plain jar this time: that one has the natives for a desktop JVM.
    testImplementation(libs.jna)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test.junit4)
}
