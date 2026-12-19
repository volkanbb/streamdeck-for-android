plugins {
    id("com.android.application")
}

android {
    namespace = "com.streamdeck.tablet"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.streamdeck.tablet"
        // Android 4.1 ve üstü: bilinmeyen eski tabletleri de kapsar.
        minSdk = 16
        targetSdk = 34
        versionCode = 1
        versionName = "0.1"
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = false
            // Kişisel kullanım: yan yükleme için debug anahtarıyla imzala.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}
