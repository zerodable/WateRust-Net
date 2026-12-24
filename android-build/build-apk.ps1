# WateRust Net — 1-Click Android ARM64 Tablet APK Builder
# All Android artifacts stay cleanly isolated inside android-build/

param(
    [switch]$Debug
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RootDir = Split-Path -Parent $ScriptDir

if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk" }
if (-not $env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME = "$env:ANDROID_HOME\ndk\26.1.10909125" }
if (-not $env:JAVA_HOME) {
    $jdk = Get-ChildItem "C:\Program Files\Microsoft" -Directory -Filter "jdk-17*" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($jdk) { $env:JAVA_HOME = $jdk.FullName }
}
$env:PATH = "$env:JAVA_HOME\bin;$env:ANDROID_HOME\platform-tools;$env:PATH"

Write-Host "=== [1/2] Compiling Rust + OWA-EPANET 2.3 C Engine for Android ARM64 ===" -ForegroundColor Cyan
Push-Location $RootDir
try {
    $jniOut = Join-Path $ScriptDir "app\src\main\jniLibs"
    $env:CARGO_TARGET_DIR = Join-Path $ScriptDir "target"
    New-Item -ItemType Directory -Force -Path $jniOut | Out-Null
    $cargoArgs = @("ndk", "-t", "arm64-v8a", "-P", "26", "-o", $jniOut, "build", "--lib")
    if (-not $Debug) { $cargoArgs += "--release" }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo-ndk build gagal (exit $LASTEXITCODE)" }
} finally {
    Pop-Location
}

Write-Host "=== [2/2] Packaging Android APK via Gradle ===" -ForegroundColor Cyan
Push-Location $ScriptDir
try {
    $gradlew = Join-Path $ScriptDir "gradlew.bat"
    $task = if ($Debug) { "assembleDebug" } else { "assembleRelease" }
    if (Test-Path $gradlew) {
        & $gradlew $task
    } else {
        & gradle $task
    }
    if ($LASTEXITCODE -ne 0) { throw "Gradle APK build gagal (exit $LASTEXITCODE)" }
} finally {
    Pop-Location
}

$apkDir = if ($Debug) { "app\build\outputs\apk\debug" } else { "app\build\outputs\apk\release" }
$apkPath = Join-Path $ScriptDir $apkDir
Write-Host "=== SELESAI! Output APK di: $apkPath ===" -ForegroundColor Green
Get-ChildItem $apkPath -Filter "*.apk" | Select-Object Name, Length, LastWriteTime
