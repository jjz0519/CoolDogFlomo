param(
    [string]$NdkHome = $env:ANDROID_NDK_HOME
)

$ErrorActionPreference = "Stop"

if (-not $NdkHome) {
    $candidates = @(
        "E:\softwares\Android-SDK\ndk\android-ndk-r27c",
        "$env:LOCALAPPDATA\Android\Sdk\ndk\android-ndk-r27c"
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) { $NdkHome = $c; break }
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

Write-Host "Cross-compiling core-uniffi for aarch64-linux-android using $ClangCmd..."
cargo build -p core-uniffi --target aarch64-linux-android --release --offline

$SoPath = "target\aarch64-linux-android\release\libcore_uniffi.so"
if (-not (Test-Path $SoPath)) {
    throw "Expected Android shared library not found at $SoPath"
}

$SizeKB = [math]::Round((Get-Item $SoPath).Length / 1KB, 1)
Write-Host "Built $SoPath ($SizeKB KB)"
