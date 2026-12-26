import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
}

// Tını on Android: KompozActivity (the `:kompoz` module) showing the app's library, libtini.so — the workspace's
// `tini` crate (app/) built as a cdylib by cargo-ndk for each ABI (`cargoNdk` below), from the Cargo workspace one
// folder up.
val kompozrWorkspace: File = rootProject.file("..").canonicalFile
val rustAbis: List<String> =
    providers.gradleProperty("kompozr.abis").get().split(',').map(String::trim).filter(String::isNotEmpty)
val rustCrate = "tini"
// VERSION at the repository's root, for every platform; the code grows with it (0.1.0 -> 100).
val appVersion: String = rootProject.file("../VERSION").readText().trim()
val appVersionCode: Int = appVersion.split(".").map { it.takeWhile(Char::isDigit).toInt() }
    .let { (major, minor, patch) -> major * 10000 + minor * 100 + patch }
val minSdkLevel = 30
val ndkRelease = "29.0.14206865"

android {
    namespace = "com.plyg.tini"
    compileSdk {
        version = release(36)
    }
    ndkVersion = ndkRelease

    defaultConfig {
        applicationId = "com.plyg.tini"
        manifestPlaceholders["kompozrLibrary"] = rustCrate
        minSdk = minSdkLevel
        targetSdk = 36
        versionCode = appVersionCode
        versionName = appVersion
        ndk {
            abiFilters += rustAbis
        }
    }

    // The release signed with Konrul's key, as the plyGround apps are: TINI_KEYSTORE (the .jks),
    // TINI_KEYSTORE_PASSWORD, TINI_KEY_ALIAS, TINI_KEY_PASSWORD (the keystore's password if unset). Without them the
    // release APK is unsigned.
    val keystore = System.getenv("TINI_KEYSTORE")?.takeIf(String::isNotEmpty)?.let(::File)
    signingConfigs {
        if (keystore != null) create("release") {
            storeFile = keystore
            storePassword = System.getenv("TINI_KEYSTORE_PASSWORD")?.takeIf(String::isNotEmpty)
            keyAlias = System.getenv("TINI_KEY_ALIAS")?.takeIf(String::isNotEmpty)
            keyPassword = System.getenv("TINI_KEY_PASSWORD")?.takeIf(String::isNotEmpty)
                ?: System.getenv("TINI_KEYSTORE_PASSWORD")?.takeIf(String::isNotEmpty)
        }
    }
    buildTypes {
        release {
            if (keystore != null) signingConfig = signingConfigs.getByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(project(":kompoz"))
    implementation(project(":kompoz-media"))
}

/**
 * The app's Rust library for each ABI: `cargo ndk … rustc -p tini --lib --crate-type cdylib` (the crate is an rlib
 * for the desktop's program and tests; only here a cdylib), each `.so` put where AGP packs it. Cargo knows what is
 * up to date: it runs each build (in a second when nothing changed).
 */
abstract class CargoNdk : DefaultTask() {
    @get:Input abstract val abis: ListProperty<String>
    @get:Input abstract val crate: Property<String>
    @get:Input abstract val profile: Property<String>
    @get:Input abstract val workspace: Property<String>
    @get:Input abstract val ndkDirectory: Property<String>
    @get:Input abstract val platform: Property<Int>
    @get:OutputDirectory abstract val output: DirectoryProperty
    @get:Inject abstract val exec: ExecOperations

    @TaskAction
    fun build() {
        val out = output.get().asFile
        out.deleteRecursively()
        val cargo = mutableListOf("ndk")
        abis.get().forEach { cargo += listOf("-t", it) }
        cargo += listOf("--platform", platform.get().toString(), "rustc", "-p", crate.get(), "--lib")
        cargo += listOf("--crate-type", "cdylib", "--profile", profile.get())
        exec.exec {
            workingDir = File(workspace.get())
            executable = "cargo"
            args(cargo)
            environment("ANDROID_NDK_HOME", ndkDirectory.get())
        }
        val target = System.getenv("CARGO_TARGET_DIR")?.let(::File) ?: File(workspace.get(), "target")
        val profileDir = if (profile.get() == "dev") "debug" else profile.get()
        val triples = mapOf(
            "arm64-v8a" to "aarch64-linux-android",
            "x86_64" to "x86_64-linux-android",
            "armeabi-v7a" to "armv7-linux-androideabi",
            "x86" to "i686-linux-android",
        )
        for (abi in abis.get()) {
            val triple = triples[abi] ?: throw GradleException("no Rust target for the ABI $abi")
            val library = "lib${crate.get()}.so"
            val built = File(target, "$triple/$profileDir/$library")
            if (!built.isFile) throw GradleException("cargo-ndk left no $built")
            built.copyTo(File(out, "$abi/$library"), overwrite = true)
        }
    }
}

val cargoNdk = tasks.register<CargoNdk>("cargoNdk") {
    abis.set(rustAbis)
    crate.set(rustCrate)
    profile.set(providers.gradleProperty("kompozr.cargoProfile"))
    workspace.set(kompozrWorkspace.path)
    ndkDirectory.set(androidComponents.sdkComponents.sdkDirectory.map { it.dir("ndk/$ndkRelease").asFile.path })
    platform.set(minSdkLevel)
    output.set(layout.buildDirectory.dir("rustJniLibs"))
    outputs.upToDateWhen { false }
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoNdk, CargoNdk::output)
    }
}
