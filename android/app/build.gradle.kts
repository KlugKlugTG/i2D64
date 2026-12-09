plugins {
    id("com.android.application")
}

// Signing: every APK this repo publishes is signed with the same dev key
// (android/keystore/i2d64-dev.jks) and a rising versionCode, so a freshly
// downloaded build installs *over* the previous one and keeps imported apps,
// settings and saves. The key is a dev-only identity for GitHub builds — it
// is not a store upload key, and a maintainer can swap it for their own by
// pointing I2D64_KEYSTORE_PATH at a different store. Without any store Gradle
// falls back to the standard throwaway debug key.
fun envOr(name: String, fallback: String): String =
    System.getenv(name)?.takeIf { it.isNotBlank() } ?: fallback

val devKeystoreFile =
    System.getenv("I2D64_KEYSTORE_PATH")?.let { file(it) }
        ?: rootProject.file("keystore/i2d64-dev.jks")
val devKeystore = devKeystoreFile.takeIf { it.isFile }

val buildVersionCode: Int = envOr("I2D64_VERSION_CODE", "1000").toIntOrNull() ?: 1000
val buildVersionName: String = envOr("I2D64_VERSION_NAME", "0.1.0")

android {
    namespace = "org.i2d64"
    compileSdk = 35

    defaultConfig {
        applicationId = "org.i2d64"
        minSdk = 26
        targetSdk = 35
        versionCode = buildVersionCode
        versionName = buildVersionName
        ndk {
            abiFilters.add("arm64-v8a")
        }
    }

    signingConfigs {
        if (devKeystore != null) {
            create("dev") {
                storeFile = devKeystore
                storePassword = envOr("I2D64_KEYSTORE_PASSWORD", "i2d64dev")
                keyAlias = envOr("I2D64_KEY_ALIAS", "i2d64")
                keyPassword = envOr("I2D64_KEY_PASSWORD", "i2d64dev")
            }
        }
    }

    buildTypes {
        debug {
            if (devKeystore != null) {
                signingConfig = signingConfigs.getByName("dev")
            }
        }
        release {
            isMinifyEnabled = false
            if (devKeystore != null) {
                signingConfig = signingConfigs.getByName("dev")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
