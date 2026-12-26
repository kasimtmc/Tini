// Tını on Android: the app (`:app`) and KompozR's Android side (`:kompoz`, the Kotlin half of kompoz-platform),
// the Rust library built by cargo-ndk from the app's build (`./gradlew assembleDebug`).

pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

// KompozR's Android modules, where Cargo has their crates (a path dependency's folder, or the checkout of a git one):
// `cargo metadata`'s manifests. kompoz-platform's android/ module is `:kompoz` (KompozActivity, what every module
// compiles against; at v0.4.0 it also reads the system's and the wallpaper's colours); a library's is its crate's
// name. `:kompoz-media` is there for its MediaCodec helper (KompozR's own engine); at v0.4.0 it brings Media3 with
// it, which Tını itself never uses.
val kompozModules: Map<String, File> = run {
    val process = ProcessBuilder("cargo", "metadata", "--format-version", "1", "--manifest-path",
        rootDir.resolve("../Cargo.toml").path)
        .redirectError(ProcessBuilder.Redirect.INHERIT)
        .start()
    val json = process.inputStream.bufferedReader().readText()
    if (process.waitFor() != 0) throw GradleException("cargo metadata failed for ../Cargo.toml")
    val crates = Regex("\"manifest_path\":\"((?:[^\"\\\\]|\\\\.)*)\"").findAll(json)
        .map { File(it.groupValues[1].replace("\\\\", "\\")).parentFile }
        .associateBy { it.name }
    mapOf("kompoz" to "kompoz-platform", "kompoz-media" to "kompoz-media").mapValues { (_, crate) ->
        crates[crate]?.resolve("android") ?: throw GradleException("$crate isn't among the app's crates (cargo metadata)")
    }
}

rootProject.name = "tini"
include(":app")
for ((name, dir) in kompozModules) {
    include(":$name")
    project(":$name").projectDir = dir
}
