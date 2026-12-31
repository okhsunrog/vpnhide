import org.gradle.api.tasks.Exec
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import java.io.FileInputStream
import java.security.MessageDigest
import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    // kotlin-android removed: AGP 9+ has built-in Kotlin support.
    alias(libs.plugins.kotlin.atomicfu)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.detekt)
}

// Static analysis that ktlint (style only) can't do: function/file length,
// cyclomatic/cognitive complexity, dead private members, common bug patterns.
// Runs clean with no baseline — genuinely-inherent length/complexity (shell
// templates, lookup tables, the priority-dispatch classifier) is opted out
// per-site with `@Suppress` + a reason, not hidden in a baseline file.
detekt {
    config.setFrom(rootProject.files("config/detekt/detekt.yml"))
    buildUponDefaultConfig = true
    parallel = true
    source.setFrom(files("src/main/kotlin", "src/test/kotlin"))
}

tasks.withType<io.gitlab.arturbosch.detekt.Detekt>().configureEach {
    // Generated codegen output (IfaceLists, HookIds) isn't hand-written.
    exclude("**/generated/**")
    jvmTarget = "17"
    reports {
        html.required.set(true)
        sarif.required.set(false)
        md.required.set(false)
        txt.required.set(false)
    }
}

tasks.withType<io.gitlab.arturbosch.detekt.DetektCreateBaselineTask>().configureEach {
    exclude("**/generated/**")
    jvmTarget = "17"
}

tasks.register<Exec>("ktlintCheck") {
    group = "verification"
    description = "Runs ktlint on app Kotlin sources."
    commandLine("ktlint", "$projectDir/src/**/*.kt")
}

val rustJniLibsDir = layout.buildDirectory.dir("rustNative/jniLibs")
val rustAssetsDir = layout.buildDirectory.dir("rustNative/assets")

// Resolve SDK/NDK to plain values at configuration time so the task action
// captures no Project references (configuration-cache safe). NDK version mirrors
// android.ndkVersion below.
val rustNdkVersion = "28.2.13676358"
val rustSdkDir =
    run {
        val lp = rootProject.file("local.properties")
        val fromProps =
            lp.takeIf { it.exists() }?.let { Properties().apply { load(it.inputStream()) }.getProperty("sdk.dir") }
        (fromProps ?: System.getenv("ANDROID_HOME") ?: System.getenv("ANDROID_SDK_ROOT"))?.let(::file)
            ?: error("Android SDK not found: set sdk.dir in local.properties or ANDROID_HOME.")
    }
// Prefer an explicit NDK env (ANDROID_NDK_HOME/_ROOT) the way the zygisk build
// does — the CI image installs the NDK standalone at $ANDROID_NDK_HOME, not under
// $SDK/ndk/<version>. Fall back to the SDK-managed path for local dev.
val rustNdkDir =
    (System.getenv("ANDROID_NDK_HOME") ?: System.getenv("ANDROID_NDK_ROOT"))
        ?.let(::file)
        ?.takeIf { it.isDirectory }
        ?.absolutePath
        ?: rustSdkDir.resolve("ndk/$rustNdkVersion").absolutePath
val repoDir = projectDir.parentFile.parentFile
val isWindowsHost = System.getProperty("os.name").lowercase().contains("windows")
// Production/build workspace dependencies of core-ffi, shared by Android and
// host bindings. Keep both paths on one input set; dev-only Core is not linked.
val coreFfiCrates =
    listOf(
        "checks",
        "core-ffi",
        "core-client",
        "core-rpc",
        "build-contract",
        "native-policy",
        "migration-policy",
        "diagnostic-model",
        "package-trust",
        "artifact-model",
        "protocol",
    ).map { repoDir.resolve("crates/$it") }
val coreTrustFile = providers.environmentVariable("VPNHIDE_CORE_TRUST_FILE").orNull?.let(::file)
val coreBuildSequence = providers.environmentVariable("VPNHIDE_BUILD_SEQUENCE").orElse("0")
// Existing public trust export and sequence consumed by Rust's build script;
// no private key or new installation authority is introduced.
val coreFfiBuildInputs =
    files(coreFfiCrates, repoDir.resolve("Cargo.toml"), repoDir.resolve("Cargo.lock"), listOfNotNull(coreTrustFile))
val rustAssetsOut = rustAssetsDir.get().asFile

// Opt-in x86_64 native + APK ABI for running the app on an Android x86_64
// emulator (arm64 system images don't run on x86 hosts). Enable with
// `-PvpnhideEmulatorX86` (or `vpnhideEmulatorX86=true` in gradle.properties).
// Off by default: release and normal dev builds ship both ARM ABIs. Only the
// `debug` build type honours it. See docs/avd-magisk-testing.md.
val emulatorX86 = (project.findProperty("vpnhideEmulatorX86") as String?)?.toBoolean() == true

val buildAppNative =
    tasks.register<Exec>("buildAppNative") {
        group = "build"
        description = "Builds the core-ffi client library via cargo-ndk."
        workingDir = repoDir
        environment("ANDROID_NDK_HOME", rustNdkDir)
        environment("NDK_HOME", rustNdkDir)
        // These crate roots contain only source/manifests/build scripts; target
        // output lives at the workspace root and is deliberately not an input.
        inputs.files(coreFfiBuildInputs).withPathSensitivity(PathSensitivity.RELATIVE)
        inputs.property("compiledCoreTrustConfigured", coreTrustFile != null)
        inputs.property("compiledCoreBuildSequence", coreBuildSequence)
        outputs.dir(rustJniLibsDir)
        outputs.dir(rustAssetsDir)
        commandLine(
            buildList {
                add("cargo")
                add("ndk")
                add("-t")
                add("arm64-v8a")
                // 32-bit ARM: bundled unconditionally so the release APK installs
                // on armeabi-v7a-only devices (issue #318). Cheap to always build.
                add("-t")
                add("armeabi-v7a")
                // Opt-in second ABI for the x86_64 emulator (see emulatorX86).
                if (emulatorX86) {
                    add("-t")
                    add("x86_64")
                }
                // -P 28 matches minSdk; getifaddrs needs API >= 24, so 28 is safe.
                add("-P")
                add("28")
                add("-o")
                add(rustJniLibsDir.get().asFile.absolutePath)
                // --locked: fail if Cargo.lock drifted rather than rewriting it
                // (a dirtied tree stamps the build "-dirty" via git describe).
                add("build")
                add("--profile")
                add("app-native")
                // The in-process core client (UniFFI cdylib, loaded by JNA): the app's
                // only path to config mutations. Shipped in every build type.
                add("--package")
                add("vpnhide_core_ffi")
                add("--locked")
            },
        )
        val obsoleteAssets = rustAssetsOut.resolve("bin")
        val obsoleteJniRoot = rustJniLibsDir.get().asFile
        doFirst {
            // The app ships no executables (core is the only root process): drop helper
            // binaries an older build left in this disposable generated dir.
            obsoleteAssets.deleteRecursively()
            obsoleteJniRoot.walkTopDown().filter { it.name == "libvpnhide_checks.so" }.forEach { it.delete() }
        }
    }

// Kotlin bindings for the core-ffi client, generated from the crate's UniFFI metadata at
// build time so they can never drift from the Rust side. Library mode reads metadata
// symbols, which the stripped Android build drops, so it reads an unstripped host build of
// the same crate. --no-format: the output must not depend on a locally installed ktlint.
val coreFfiBindingsDir = layout.buildDirectory.dir("generated/uniffi/kotlin")
val hostLibName =
    when {
        isWindowsHost -> "vpnhide_core_ffi.dll"
        System.getProperty("os.name").lowercase().contains("mac") -> "libvpnhide_core_ffi.dylib"
        else -> "libvpnhide_core_ffi.so"
    }
val buildCoreFfiHost =
    tasks.register<Exec>("buildCoreFfiHost") {
        group = "build"
        description = "Builds the host core-ffi library the UniFFI bindgen reads metadata from."
        workingDir = repoDir
        inputs.files(coreFfiBuildInputs).withPathSensitivity(PathSensitivity.RELATIVE)
        inputs.property("compiledCoreTrustConfigured", coreTrustFile != null)
        inputs.property("compiledCoreBuildSequence", coreBuildSequence)
        outputs.file(repoDir.resolve("target/debug/$hostLibName"))
        commandLine("cargo", "build", "--package", "vpnhide_core_ffi", "--lib", "--locked")
    }
val generateCoreFfiBindings =
    tasks.register<Exec>("generateCoreFfiBindings") {
        group = "build"
        description = "Generates the Kotlin UniFFI bindings for the core-ffi client."
        dependsOn(buildCoreFfiHost)
        workingDir = repoDir
        val hostLib = repoDir.resolve("target/debug/$hostLibName")
        val outDir = coreFfiBindingsDir.get().asFile
        inputs.file(hostLib)
        outputs.dir(outDir)
        doFirst { outDir.deleteRecursively() }
        // Generated code, held to the app's gates: compiled with warnings-as-errors (CI) and
        // linted. Silence the two findings uniffi's template trips: init checks written as
        // bare expressions, and java.lang.ref.Cleaner (API 33), which the template only uses
        // after probing for it with Class.forName, falling back to JNA's cleaner below 33.
        doLast {
            outDir.walkTopDown().filter { it.extension == "kt" }.forEach { file ->
                file.writeText(
                    file.readText().replaceFirst(
                        "@file:Suppress(\"NAME_SHADOWING\")",
                        "@file:Suppress(\"NAME_SHADOWING\", \"UNUSED_EXPRESSION\")\n" +
                            "@file:android.annotation.SuppressLint(\"NewApi\")",
                    ),
                )
            }
        }
        commandLine(
            "cargo",
            "run",
            "--quiet",
            "--locked",
            "--package",
            "vpnhide_core_ffi",
            "--features",
            "bindgen",
            "--bin",
            "uniffi-bindgen",
            "--",
            "generate",
            "--library",
            hostLib.absolutePath,
            "--language",
            "kotlin",
            "--no-format",
            "--out-dir",
            outDir.absolutePath,
        )
    }

// The offline user guide is authored once under the repo's docs/help/ (the same
// files are published from the repo) and copied into the APK assets so it ships
// offline. Sync mirrors the source tree — deleting an article removes its asset.
// help/<locale>/<id>.md + help/manifest.json land under assets/help/.
val helpDocsDir = projectDir.parentFile.parentFile.resolve("docs/help")
val helpAssetsDir = layout.buildDirectory.dir("help/assets")
val syncHelpAssets =
    tasks.register<Sync>("syncHelpAssets") {
        group = "build"
        description = "Copies docs/help (the offline guide source) into the APK assets."
        from(helpDocsDir)
        // README.md is the GitHub-facing guide index; the app reads the manifest,
        // not this, so keep it out of the APK.
        exclude("README.md")
        into(helpAssetsDir.map { it.dir("help") })
    }

tasks.named("preBuild").configure { dependsOn(buildAppNative, generateCoreFfiBindings, syncHelpAssets) }

android {
    namespace = "dev.okhsunrog.vpnhide"
    // 37 required transitively by material3 1.5.0-alpha22 (compose 1.12.0-alpha).
    compileSdk = 37

    // Pin the latest stable NDK (r28.2); r28.0 and r29 are still beta. Without
    // this AGP falls back to its bundled default, which lags behind. The Rust
    // cdylibs (zygisk/lsposed native) cross-compile against it via cargo-ndk.
    ndkVersion = "28.2.13676358"

    // Effective build version from ../scripts/build-version.py:
    //   release tag    -> "0.6.2"
    //   dev build      -> "0.6.1-5-gabc1234" (+"-dirty" if uncommitted)
    //   no git         -> VERSION file
    // Python instead of bash so Windows contributors can build without WSL.
    // Script is stdlib-only — no `uv` / pip install needed. `python` on
    // Windows, `python3` elsewhere: Ubuntu 22.04+ ships only the latter,
    // Windows python.org / Store installer ships only the former.
    val pythonExe = if (isWindowsHost) "python" else "python3"
    val buildVersion =
        providers
            .exec {
                commandLine(
                    pythonExe,
                    rootProject.projectDir.parentFile
                        .resolve("scripts/build-version.py")
                        .absolutePath,
                    "--with-code",
                )
            }.standardOutput.asText
            .get()
            .trim()
            .lines()

    // An inlined identity stays with code already loaded in system_server after an APK update.
    val hookSources = file("src/main/kotlin/dev/okhsunrog/vpnhide")
    val sharedHookSources = rootProject.file("hook-shared-sources.txt").readLines().filter { it.isNotBlank() }
    val hookDigest = MessageDigest.getInstance("SHA-256")
    val fingerprintFiles = (
        fileTree(hookSources.resolve("hook")) { include("**/*.kt") }.files +
            fileTree(hookSources.resolve("generated")) { include("**/*.kt") }.files + sharedHookSources.map(hookSources::resolve) +
            listOf(
                buildFile,
                rootProject.buildFile,
                rootProject.file("gradle/libs.versions.toml"),
                rootProject.file("gradle.properties"),
                rootProject.file("settings.gradle.kts"),
            )
    )
    fingerprintFiles.sortedBy { it.relativeTo(rootProject.projectDir).path }.forEach {
        hookDigest.update(it.relativeTo(rootProject.projectDir).path.toByteArray())
        hookDigest.update(0.toByte())
        // Release preparation edits this one literal even for a UI-only APK.
        // Keep the rest of the build settings in the loaded hook identity.
        if (it == buildFile) {
            val apkVersionCode = Regex("""(?m)^([ \t]*versionCode = )[0-9]+$""")
            hookDigest.update(it.readText().replace(apkVersionCode, "\$1<release>").toByteArray())
        } else {
            hookDigest.update(it.readBytes())
        }
        hookDigest.update(0.toByte())
    }
    val hookSourceHash = hookDigest.digest().joinToString("") { "%02x".format(it) }

    defaultConfig {
        buildConfigField("String", "HOOK_SOURCE_SHA256", "\"$hookSourceHash\"")
        applicationId = "dev.okhsunrog.vpnhide"
        minSdk = 28
        targetSdk = 36
        versionCode = 10301
        // Only a release candidate has a second line. Stable preparation owns the literal above.
        buildVersion.getOrNull(1)?.let { versionCode = it.toInt() }
        versionName = buildVersion.first()

        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a")
        }
    }

    signingConfigs {
        create("release") {
            val keystorePropertiesFile = rootProject.file("keystore.properties")
            if (keystorePropertiesFile.exists()) {
                val keystoreProperties = Properties()
                keystoreProperties.load(FileInputStream(keystorePropertiesFile))
                keyAlias = keystoreProperties["keyAlias"] as String
                keyPassword = keystoreProperties["password"] as String
                storeFile = file(keystoreProperties["storeFile"] as String)
                storePassword = keystoreProperties["password"] as String
            }
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
        debug {
            signingConfig = signingConfigs.getByName("release")
            isDebuggable = true
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
                "proguard-debug-rules.pro",
            )
            // Opt-in x86_64 (via -PvpnhideEmulatorX86) so the debug APK installs
            // on an x86_64 API-28 emulator. Release stays arm64-v8a + armeabi-v7a
            // (defaultConfig above) regardless of the flag. See docs/avd-magisk-testing.md.
            if (emulatorX86) {
                ndk {
                    abiFilters += "x86_64"
                }
            }
        }
        create("rawDebug") {
            initWith(getByName("debug"))
            signingConfig = signingConfigs.getByName("release")
            isDebuggable = true
            isMinifyEnabled = false
            isShrinkResources = false
            matchingFallbacks += listOf("debug")
        }
        // Unminified 2.x development build with the same Android identity and
        // signing configuration as main/debug. It uses the normal core endpoint.
        create("dev") {
            initWith(getByName("debug"))
            signingConfig = signingConfigs.getByName("release")
            isDebuggable = true
            isMinifyEnabled = false
            isShrinkResources = false
            matchingFallbacks += listOf("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        resources.excludes += "META-INF/*.kotlin_module"
        // Extract native libs on disk: JNA (the UniFFI runtime) dlopens the core-ffi cdylib
        // and must find a real file; AGP 9 otherwise keeps libs compressed inside the APK.
        jniLibs.useLegacyPackaging = true
    }

    // Pick up the cargo-ndk outputs (buildAppNative) as jniLibs. buildAppNative runs via
    // preBuild, so the dir is populated before the merge/package tasks read it.
    sourceSets["main"].jniLibs.srcDir(rustJniLibsDir.get().asFile)
    // Generated UniFFI bindings (generateCoreFfiBindings, via preBuild).
    sourceSets["main"].kotlin.directories.add(coreFfiBindingsDir.get().asFile.absolutePath)
    sourceSets["main"].assets.srcDir(rustAssetsDir.get().asFile)
    // Shared helper response fixtures are consumed by the JVM parser tests and
    // the Rust checks crate, so a contract change cannot update only one side.
    sourceSets["test"].resources.srcDir(repoDir.resolve("fixtures/core-probes"))
    sourceSets["test"].resources.srcDir(repoDir.resolve("fixtures/migrations"))
    // Offline guide assets synced from docs/help by syncHelpAssets (preBuild).
    sourceSets["main"].assets.srcDir(helpAssetsDir.get().asFile)

    // Skip Android Lint on test source sets. Our `src/test/` is pure JVM
    // unit-test logic (filter/recommendation builders) — no Android
    // lifecycle, no layouts, no context misuse. Functional bugs are
    // caught by `:app:testDebugUnitTest`. Saves ~15–20 s of
    // `lintAnalyze*Test` per Lint run.
    //
    // We deliberately leave `checkReleaseBuilds` at its default (true):
    // CI invokes `:app:lintDebug` on PRs (so the release variant isn't
    // analysed there), but ad-hoc `./gradlew :app:lint` on a release
    // build still catches R8/ProGuard-specific issues like MissingRules.
    lint {
        checkTestSources = false
        // Fail the build on unused resources. The detector already runs in the
        // CI `:app:lintDebug` step (as a warning), so gating on it costs no
        // extra time and stops dead strings/resources from accumulating. The
        // app has no dynamic resource lookups (getIdentifier / by-name), so the
        // analysis is exhaustive and false-positive-free here.
        error += "UnusedResources"
    }
}

// The dev build carries an explicit pre-release version, independent of the
// git-derived versionName the shipping builds use.
androidComponents {
    onVariants(selector().withBuildType("dev")) { variant ->
        variant.outputs.forEach { output ->
            output.versionName.set("2.0.0-alpha0")
        }
    }
}

// Compiler warnings are errors in CI (`-PvpnhideWarningsAsErrors`), not locally:
// a warning mid-edit is information, not a reason to stop the build. The module
// compiles clean, so the gate only has to keep it that way — and the toolchain
// that decides what warns is pinned (Gradle via the wrapper, AGP/Kotlin/Compose
// in libs.versions.toml, NDK by ndkVersion above, JDK by the CI image), so new
// warnings arrive with a deliberate version bump and get dealt with there.
// A warning that is genuinely correct to keep gets an @Suppress at its site.
val warningsAsErrors = (project.findProperty("vpnhideWarningsAsErrors") as String?)?.toBoolean() == true

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
        allWarningsAsErrors.set(warningsAsErrors)
    }
}

dependencies {
    // Xposed API — compileOnly so it's not bundled into the APK.
    compileOnly("de.robv.android.xposed:api:82")

    // Compose UI
    implementation(libs.core.ktx)
    implementation(libs.activity.compose)
    implementation(libs.appcompat)
    implementation(platform(libs.compose.bom.get()))
    implementation(libs.compose.ui)
    implementation(libs.compose.material3)
    implementation("androidx.compose.material:material-icons-extended")
    // Reactive theme/settings store (replaces ad-hoc SharedPreferences for UI prefs).
    implementation(libs.datastore.preferences)
    implementation(libs.kotlinx.serialization.json)
    // CommonMark parser (+ GFM tables) for the offline help articles. We keep our
    // own Compose renderer over its AST, so links (vpnhide://, article:, relative)
    // and CJK soft-break joining stay under our control.
    implementation(libs.commonmark)
    implementation(libs.commonmark.ext.gfm.tables)
    implementation(libs.work.runtime.ktx)
    // Material You color-scheme generation + harmonization (seed -> full M3 scheme,
    // AMOLED, contrast, palette styles). Powers VpnHideTheme.
    implementation(libs.material.kolor)
    // iOS-style continuous ("squircle") corners for CornerStyle.Smooth.
    implementation(libs.squircle.shape)
    implementation("io.github.oikvpqya.compose.fastscroller:fastscroller-material3:0.3.2")
    implementation("io.github.oikvpqya.compose.fastscroller:fastscroller-indicator:0.3.2")
    implementation(libs.compose.ui.tooling.preview)
    debugImplementation(libs.compose.ui.tooling)
    add("rawDebugImplementation", libs.compose.ui.tooling)

    // JNA is the UniFFI Kotlin runtime's loader for the core-ffi cdylib (Native.register).
    // @aar pulls the per-ABI libjnidispatch.so. Every build type: core is the app's only
    // path to config mutations.
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    // Host JVM unit tests touch the bindings' types; the plain jar has no Android natives.
    testImplementation("net.java.dev.jna:jna:5.17.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    // Virtual-clock coroutine tests (runTest): the Situation grace re-emission.
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.11.0")
}

// Executable local-policy FFI contracts use the same host library as binding generation.
tasks.withType<Test>().configureEach {
    dependsOn(buildCoreFfiHost)
    // Local Rust policy changes must invalidate cached JVM/FFI results too.
    inputs.file(repoDir.resolve("target/debug/$hostLibName")).withPathSensitivity(PathSensitivity.NONE)
    systemProperty("jna.library.path", repoDir.resolve("target/debug").absolutePath)
}
