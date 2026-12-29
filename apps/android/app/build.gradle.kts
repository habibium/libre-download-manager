import java.util.Properties
import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

val workspace = rootProject.layout.projectDirectory.dir("../..")
val lowestAndroid = 30
val abiTargets = mapOf(
    "arm64-v8a" to "aarch64-linux-android",
    "armeabi-v7a" to "armv7-linux-androideabi",
    "x86_64" to "x86_64-linux-android",
)

/** For quick builds: `-Pldm.abis=x86_64`. */
val requestedAbis = providers.gradleProperty("ldm.abis").map { it.split(',') }.getOrElse(abiTargets.keys.toList())

/** Without them, `-Pldm.videos=false`, the app is a third as large and saves pages instead of their videos. */
val bringsPrograms = providers.gradleProperty("ldm.videos").map(String::toBoolean).getOrElse(true)

fun lineOf(file: String, pattern: String) =
    providers.fileContents(workspace.file(file)).asText
        .map { Regex(pattern).find(it)?.groupValues?.get(1) ?: error("$file: nothing matches $pattern") }

val appVersion = lineOf("Cargo.toml", "(?m)^version = \"([^\"]+)\"").get()

/** Grows from each beta to the next and on to the final version: 0.1.0-beta.2 is 100032, and 0.1.0 is 100099. */
fun codeOf(version: String): Int {
    val parts = Regex("""(\d+)\.(\d+)\.(\d+)(?:-(alpha|beta|rc)\.(\d+))?""").matchEntire(version)?.groupValues
        ?: error("$version is not like 1.2.3 or 1.2.3-beta.4")
    val (major, minor, patch) = parts.slice(1..3).map(String::toInt)
    val stage = if (parts[4].isEmpty()) 99 else listOf("alpha", "beta", "rc").indexOf(parts[4]) * 30 + parts[5].toInt()
    return ((major * 1_000 + minor) * 1_000 + patch) * 100 + stage
}

val signing = signingKey()

android {
    namespace = "io.github.habibium.libredownloadmanager"
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = namespace
        minSdk { version = release(lowestAndroid) }
        targetSdk { version = release(37) }
        versionName = appVersion
        versionCode = codeOf(appVersion)
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        if (signing != null) {
            create("release") {
                storeFile = signing.file
                storePassword = signing.password
                keyAlias = signing.alias
                keyPassword = signing.keyPassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.getByName(if (signing != null) "release" else "debug")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    splits {
        abi {
            isEnable = true
            reset()
            include(*requestedAbis.toTypedArray())
            isUniversalApk = true
        }
    }

    packaging {
        // JNA brings more than the engine is built for.
        jniLibs.excludes += listOf("lib/armeabi/**", "lib/mips*/**", "lib/x86/**")
        // Programs have to be unpacked to be started, and these two are archives.
        jniLibs.useLegacyPackaging = true
        jniLibs.keepDebugSymbols += listOf("**/libstdlib.so", "**/libytdlp.so")
        resources.excludes += listOf("META-INF/*.version", "kotlin/**", "DebugProbesKt.bin")
    }

    // Material brings the few words it needs in some 80 languages.
    androidResources.localeFilters += "en"

    lint {
        warningsAsErrors = true
        // New versions appear without any change to this project.
        disable += listOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion")
        // The logo is detailed, but never drawn repeatedly.
        disable += "VectorPath"
        // Only for app bundles. The app is handed out as APKs.
        disable += "AppBundleLocaleChanges"
        // Does not see through the variable that holds the ABIs.
        disable += "ChromeOsAbiSupport"
    }
}

dependencies {
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.core)
    implementation(libs.kotlinx.coroutines)
    implementation(variantOf(libs.jna) { artifactType("aar") })
    implementation(libs.rustls.platform.verifier) {
        // The Kotlin and the Rust half of the certificate check belong together.
        version {
            strictly(
                lineOf("Cargo.lock", "name = \"rustls-platform-verifier-android\"\nversion = \"([^\"]+)\"").get()
            )
        }
    }

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)

    androidTestImplementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(libs.androidx.compose.ui.test)
    androidTestImplementation(libs.androidx.test.ext)
    androidTestImplementation(libs.androidx.test.runner)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
}

// The engine

abstract class CargoTask : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Internal
    abstract val workspace: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @get:Inject
    abstract val processes: ExecOperations

    @get:Inject
    abstract val files: FileSystemOperations

    @get:Internal
    protected val targetDir: File get() = workspace.dir("target").get().asFile

    protected fun cargo(command: List<String>, environment: Map<String, String> = emptyMap()) {
        // Android Studio does not always have the search path of a shell.
        val installed = File(System.getProperty("user.home"), ".cargo/bin/cargo")
        processes.exec {
            workingDir = workspace.get().asFile
            environment(environment + ("CARGO_TARGET_DIR" to targetDir.path))
            commandLine(listOf(if (installed.exists()) installed.path else "cargo") + command)
        }
    }
}

@CacheableTask
abstract class BuildEngine : CargoTask() {
    /** ABI to Rust target. */
    @get:Input
    abstract val targets: MapProperty<String, String>

    @get:Input
    abstract val lowestApi: Property<Int>

    @get:Input
    abstract val ndkVersion: Property<String>

    @get:Internal
    abstract val ndk: DirectoryProperty

    @TaskAction
    fun build() {
        val host = ndk.dir("toolchains/llvm/prebuilt").get().asFile.listFiles()?.singleOrNull()
        val tools = File(host ?: error("The NDK ${ndkVersion.get()} is incomplete"), "bin")
        files.delete { delete(output) }
        for ((abi, target) in targets.get()) {
            val compiler = File(tools, "${target.replace("armv7-", "armv7a-")}${lowestApi.get()}-clang").path
            val name = target.replace('-', '_')
            cargo(
                listOf("rustc", "--locked", "--release", "--package", "ldm-ffi", "--lib", "--crate-type", "cdylib") +
                    listOf("--target", target),
                mapOf(
                    "CC_$name" to compiler,
                    "AR_$name" to File(tools, "llvm-ar").path,
                    "CARGO_TARGET_${name.uppercase()}_LINKER" to compiler,
                ),
            )
            files.copy {
                from(File(targetDir, "$target/release/libldm_ffi.so"))
                into(output.dir(abi))
            }
        }
    }
}

@CacheableTask
abstract class GenerateBindings : CargoTask() {
    @TaskAction
    fun generate() {
        files.delete { delete(output) }
        val options = listOf("--locked", "--package", "ldm-ffi", "--features", "bindgen")
        // `cargo run` alone would not put the library, which the generator reads, into its place.
        cargo(listOf("build") + options)
        val library = File(targetDir, "debug/${System.mapLibraryName("ldm_ffi")}").path
        cargo(
            listOf("run") + options + listOf("--bin", "uniffi-bindgen", "--") +
                listOf("generate", library, "--language", "kotlin", "--no-format") +
                listOf("--out-dir", output.get().asFile.path),
        )
    }
}

/** The programs for videos, which come from other projects. */
@CacheableTask
abstract class BuildPrograms : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val scripts: DirectoryProperty

    @get:Input
    abstract val abis: ListProperty<String>

    @get:Input
    abstract val lowestApi: Property<Int>

    @get:Input
    abstract val ndkVersion: Property<String>

    @get:Internal
    abstract val ndk: DirectoryProperty

    /** What was fetched once is not fetched again. */
    @get:Internal
    abstract val downloads: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @get:Inject
    abstract val processes: ExecOperations

    @TaskAction
    fun build() {
        output.get().asFile.deleteRecursively()
        for (abi in abis.get()) {
            processes.exec {
                val places = listOf(ndk.get(), downloads.get(), output.dir(abi).get()).map { it.asFile.path }
                commandLine(listOf("sh", scripts.file("build.sh").get().asFile.path, abi, "${lowestApi.get()}") + places)
            }
        }
    }
}

/** The app shows them, see Licenses.kt. */
@CacheableTask
abstract class CollectLicenses : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val texts: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @get:Inject
    abstract val files: FileSystemOperations

    @TaskAction
    fun collect() {
        files.sync {
            from(texts)
            into(output)
        }
    }
}

fun CargoTask.useWorkspace() {
    group = "build"
    workspace = rootProject.layout.projectDirectory.dir("../..")
    sources.from(
        workspace.file("Cargo.toml"),
        workspace.file("Cargo.lock"),
        listOf("ldm-ffi", "ldm-engine", "ldm-types", "ldm-media", "ldm-torrent", "ldm-archive").map { crate ->
            workspace.dir("crates/$crate").map { it.asFileTree.matching { exclude("tests/**") } }
        },
    )
}

val buildEngine = tasks.register<BuildEngine>("buildEngine") {
    description = "Compiles the download engine for each ABI."
    useWorkspace()
    targets = abiTargets.filterKeys { it in requestedAbis }
    lowestApi = lowestAndroid
    ndkVersion = android.ndkVersion
    ndk = androidComponents.sdkComponents.ndkDirectory
}

val generateBindings = tasks.register<GenerateBindings>("generateBindings") {
    description = "Generates the Kotlin side of the download engine."
    useWorkspace()
}

val buildPrograms = tasks.register<BuildPrograms>("buildPrograms") {
    group = "build"
    description = "Fetches and compiles the programs for videos for each ABI."
    scripts = rootProject.layout.projectDirectory.dir("programs")
    abis = abiTargets.keys.filter { it in requestedAbis }
    lowestApi = lowestAndroid
    ndkVersion = android.ndkVersion
    ndk = androidComponents.sdkComponents.ndkDirectory
    downloads = File(gradle.gradleUserHomeDir, "caches/ldm-programs")
}

val collectLicenses = tasks.register<CollectLicenses>("collectLicenses") {
    description = "Collects the license of the app and those of its libraries."
    texts.from(listOf("LICENSE", "licenses/rust-libraries.txt", "licenses/android-libraries.txt").map(workspace::file))
}

androidComponents.onVariants { variant ->
    variant.sources.assets?.addGeneratedSourceDirectory(collectLicenses, CollectLicenses::output)
    if (bringsPrograms) variant.sources.jniLibs?.addGeneratedSourceDirectory(buildPrograms, BuildPrograms::output)
    variant.sources.jniLibs?.addGeneratedSourceDirectory(buildEngine, BuildEngine::output)
    variant.sources.kotlin?.addGeneratedSourceDirectory(generateBindings, GenerateBindings::output)
}

// Signing

class SigningKey(val file: File, val password: String, val alias: String, val keyPassword: String)

/**
 * From `keystore.properties` or, with the same names, from the environment. Without a key, release builds
 * are signed for this computer only: they can be installed, but not updated by a build from elsewhere.
 */
fun signingKey(): SigningKey? {
    val names = listOf("LDM_KEYSTORE", "LDM_KEYSTORE_PASSWORD", "LDM_KEY_ALIAS", "LDM_KEY_PASSWORD")
    val saved = Properties()
    val savedText = providers.fileContents(rootProject.layout.projectDirectory.file("keystore.properties")).asText
    savedText.orNull?.let { saved.load(it.reader()) }
    val (file, password, alias, keyPassword) = names.map { name ->
        providers.environmentVariable(name).orNull?.ifEmpty { null } ?: saved.getProperty(name)
    }
    if (file == null && password == null && alias == null) return null
    fun missing(name: String): Nothing = throw GradleException("$name is missing. See docs/android.md.")
    return SigningKey(
        rootProject.file(file ?: missing(names[0])),
        password ?: missing(names[1]),
        alias ?: missing(names[2]),
        keyPassword ?: password,
    )
}
