import java.util.Properties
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

    // Every build signed with Konrul's key when it is on the machine, as the plyGround apps are, so a debug Tını and an
    // installed Konrul share it: from TINI_KEYSTORE (the .jks), TINI_KEYSTORE_PASSWORD, TINI_KEY_ALIAS and
    // TINI_KEY_PASSWORD (the keystore's password if unset), the CI's; else from ~/.android-keys/plyground.properties
    // (storeFile, a leading ~ the home; storePassword, keyAlias, keyPassword), read by Gradle alone. Without a key the
    // debug build has Android's debug key and the release APK is unsigned.
    val key: SigningKey? = signingKey()
    signingConfigs {
        if (key != null) create("plyground") {
            storeFile = key.storeFile
            storePassword = key.storePassword
            keyAlias = key.keyAlias
            keyPassword = key.keyPassword
        }
    }
    buildTypes {
        debug {
            if (key != null) signingConfig = signingConfigs.getByName("plyground")
        }
        release {
            if (key != null) signingConfig = signingConfigs.getByName("plyground")
        }
    }
    // Konrul's API permission, which the main manifest declares (signature-level), is left undeclared without the key:
    // two apps signed with different keys can't declare the same permission (an installed Konrul's would make the
    // install fail). src/unsigned/AndroidManifest.xml removes it.
    if (key == null) {
        sourceSets.getByName("debug").manifest.srcFile("src/unsigned/AndroidManifest.xml")
        sourceSets.getByName("release").manifest.srcFile("src/unsigned/AndroidManifest.xml")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

/** A signing key: its keystore and what opens it. */
class SigningKey(val storeFile: File, val storePassword: String?, val keyAlias: String?, val keyPassword: String?)

/** Konrul's key, from the CI's TINI_KEYSTORE* variables, else ~/.android-keys/plyground.properties; none without both. */
fun signingKey(): SigningKey? {
    fun env(name: String) = System.getenv(name)?.takeIf(String::isNotEmpty)
    env("TINI_KEYSTORE")?.let { store ->
        return SigningKey(File(store), env("TINI_KEYSTORE_PASSWORD"), env("TINI_KEY_ALIAS"),
            env("TINI_KEY_PASSWORD") ?: env("TINI_KEYSTORE_PASSWORD"))
    }
    // (the home of the environment Gradle runs in, as a shell's ~ is)
    val home = System.getenv("HOME")?.takeIf(String::isNotEmpty) ?: System.getProperty("user.home")
    val file = File(home, ".android-keys/plyground.properties")
    if (!file.isFile) return null
    val props = Properties()
    file.inputStream().use { props.load(it) }
    val store = props.getProperty("storeFile")?.trim()?.takeIf(String::isNotEmpty) ?: return null
    val path = if (store == "~" || store.startsWith("~/")) home + store.removePrefix("~") else store
    val storePassword = props.getProperty("storePassword")
    return SigningKey(File(path), storePassword, props.getProperty("keyAlias"),
        props.getProperty("keyPassword")?.takeIf(String::isNotEmpty) ?: storePassword)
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
