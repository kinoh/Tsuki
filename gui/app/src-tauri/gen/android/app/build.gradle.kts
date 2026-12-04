import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val firebaseSettings = listOf("FCM_APPLICATION_ID", "FCM_PROJECT_ID", "FCM_API_KEY")
    .associateWith { System.getenv(it).orEmpty().trim() }

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

android {
    compileSdk = 36
    namespace = "pro.kinon.tsuki_gui"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "pro.kinon.tsuki_gui"
        minSdk = 24
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
        firebaseSettings.forEach { (name, value) ->
            require(!value.contains('"') && !value.contains('\\')) { "$name contains a quote or backslash" }
            buildConfigField("String", name, "\"$value\"")
        }
    }
    buildTypes {
        getByName("debug") {
            applicationIdSuffix = ".local.debug"
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            isMinifyEnabled = true
            proguardFiles(
                *fileTree(".") { include("**/*.pro") }
                    .plus(getDefaultProguardFile("proguard-android-optimize.txt"))
                    .toList().toTypedArray()
            )
        }
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
    buildFeatures {
        buildConfig = true
    }
}

rust {
    rootDirRel = "../../../"
}

// 通知（FCM）の設定は、ビルド時の環境変数から BuildConfig に入れる。配布版では必須で、無ければビルドを止める。
// 手元の debug ビルドは無くても作れ、そのときアプリは通知を登録しない理由をログに残す。
val missingFirebaseSettings = firebaseSettings.filterValues { it.isEmpty() }.keys
if (missingFirebaseSettings.isNotEmpty()) {
    logger.warn("${missingFirebaseSettings.joinToString()} not set: push notifications are disabled in this build")
    gradle.taskGraph.whenReady {
        if (allTasks.any { it.project == project && it.name.contains("Release") }) {
            throw GradleException("${missingFirebaseSettings.joinToString()} must be set for release builds to receive push notifications")
        }
    }
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation(platform("com.google.firebase:firebase-bom:33.7.0"))
    implementation("com.google.firebase:firebase-messaging")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = "tauri.build.gradle.kts")