plugins { id("com.android.application") version "9.5.0" }

android {
    namespace = "pro.kinon.tsuki_gui"
    compileSdk = 36
    defaultConfig {
        applicationId = "pro.kinon.tsuki_gui"
        minSdk = 24
        targetSdk = 36
        versionCode = 2000
        versionName = "0.2.0"
    }
    flavorDimensions += "server"
    productFlavors {
        create("production") {
            dimension = "server"
            buildConfigField("String", "SERVER", "\"https://TSUKI_HOST\"")
        }
        create("local") {
            dimension = "server"
            applicationIdSuffix = ".local"
            buildConfigField("String", "SERVER", "\"http://127.0.0.1:4310\"")
        }
    }
    buildTypes { debug { applicationIdSuffix = ".debug" } }
    buildFeatures { buildConfig = true }
}
