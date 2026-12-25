import groovy.json.JsonOutput
import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputFile
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

abstract class ExportRuntimeArtifacts : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.ABSOLUTE)
    abstract val runtimeFiles: ConfigurableFileCollection

    @get:OutputFile
    abstract val inventoryFile: RegularFileProperty

    @TaskAction
    fun export() {
        val output = inventoryFile.get().asFile
        output.parentFile.mkdirs()
        output.writeText(JsonOutput.toJson(runtimeFiles.files.sortedBy { it.name }.map { it.absolutePath }))
    }
}

val revision = providers.environmentVariable("EX_AGENT_BUILD_REVISION").orElse("development").get()
require(revision == "development" || revision.matches(Regex("[0-9a-f]{40}")))

android {
    namespace = "com.exzone.agent.mobile"
    compileSdk = 36
    buildToolsVersion = "35.0.0"
    defaultConfig {
        applicationId = "com.exzone.agent.mobile"
        minSdk = 26
        targetSdk = 36
        versionCode = 5
        versionName = "1.1.0-rc.5"
        buildConfigField("String", "BUILD_REVISION", "\"$revision\"")
    }
    buildFeatures { buildConfig = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    lint { abortOnError = true; checkReleaseBuilds = true }
    buildTypes {
        release { isMinifyEnabled = false }
    }
}

kotlin {
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}

dependencies {
    implementation("androidx.activity:activity:1.13.0")
    testImplementation("junit:junit:4.13.2")
}

tasks.register<ExportRuntimeArtifacts>("exportDebugRuntimeArtifacts") {
    runtimeFiles.from(configurations.named("debugRuntimeClasspath"))
    inventoryFile.set(layout.buildDirectory.file("reports/runtime-artifacts.json"))
}
