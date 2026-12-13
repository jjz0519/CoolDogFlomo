param(
    [string]$NdkHome = $env:ANDROID_NDK_HOME,
    [switch]$Offline,
    [switch]$InstallAppLibs
)

$ErrorActionPreference = "Stop"

if (-not $NdkHome) {
    $candidates = @(
        "$env:ANDROID_HOME\ndk\android-ndk-r27c",
        "$env:LOCALAPPDATA\Android\Sdk\ndk\android-ndk-r27c",
        "E:\softwares\Android-SDK\ndk\android-ndk-r27c"
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path $c)) { $NdkHome = $c; break }
    }
}

if (-not $NdkHome -or -not (Test-Path $NdkHome)) {
    throw "Android NDK not found. Set ANDROID_NDK_HOME or pass -NdkHome."
}

$ToolchainBin = Join-Path $NdkHome "toolchains\llvm\prebuilt\windows-x86_64\bin"
$ClangCmd = Join-Path $ToolchainBin "aarch64-linux-android24-clang.cmd"
$ArExe = Join-Path $ToolchainBin "llvm-ar.exe"

if (-not (Test-Path $ClangCmd)) {
    throw "NDK clang not found at $ClangCmd"
}

$env:PATH = "$env:USERPROFILE\.cargo\bin;$ToolchainBin;$env:PATH"
$env:CC_aarch64_linux_android = $ClangCmd
$env:AR_aarch64_linux_android = $ArExe
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $ClangCmd
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS = "-C link-arg=-Wl,-z,max-page-size=16384"

Write-Host "Cross-compiling core-uniffi for aarch64-linux-android using $ClangCmd..."
$cargoArgs = @("build", "-p", "core-uniffi", "--target", "aarch64-linux-android", "--release")
if ($Offline) {
    $cargoArgs += "--offline"
}
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) {
    throw "cargo build failed with exit code $LASTEXITCODE"
}

$SoPath = "target\aarch64-linux-android\release\libcore_uniffi.so"
if (-not (Test-Path $SoPath)) {
    throw "Expected Android shared library not found at $SoPath"
}

$SizeKB = [math]::Round((Get-Item $SoPath).Length / 1KB, 1)
Write-Host "Built $SoPath ($SizeKB KB)"

if ($InstallAppLibs) {
    $JniDir = "apps\android\app\src\main\jniLibs\arm64-v8a"
    New-Item -ItemType Directory -Force -Path $JniDir | Out-Null
    $DestSo = Join-Path $JniDir "libcore_uniffi.so"
    Copy-Item -Force $SoPath $DestSo

    $StripExe = Join-Path $ToolchainBin "llvm-strip.exe"
    if (Test-Path $StripExe) {
        & $StripExe --strip-unneeded $DestSo
        if ($LASTEXITCODE -ne 0) {
            throw "llvm-strip failed with exit code $LASTEXITCODE"
        }
        $StrippedKB = [math]::Round((Get-Item $DestSo).Length / 1KB, 1)
        Write-Host "Copied & stripped libcore_uniffi.so -> $DestSo ($StrippedKB KB)"
    } else {
        Write-Host "Copied libcore_uniffi.so -> $DestSo"
    }

    Write-Host "Generating UniFFI Kotlin bindings..."
    $bindgenOut = "apps\android\app\src\main\java"
    $smokeOut = "apps\android\bindings-smoke\generated"
    $uniffiConfig = "crates\core-uniffi\uniffi.toml"
    & cargo run -p core-uniffi --features bindgen-cli --bin uniffi-bindgen -- `
        generate --library $SoPath --config $uniffiConfig --language kotlin --out-dir $bindgenOut
    if ($LASTEXITCODE -ne 0) {
        throw "uniffi-bindgen failed with exit code $LASTEXITCODE"
    }
    & cargo run -p core-uniffi --features bindgen-cli --bin uniffi-bindgen -- `
        generate --library $SoPath --language kotlin --out-dir $smokeOut
    if ($LASTEXITCODE -ne 0) {
        throw "uniffi-bindgen (smoke) failed with exit code $LASTEXITCODE"
    }
    Write-Host "Generated Kotlin bindings into $bindgenOut and $smokeOut"
}
