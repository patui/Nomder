<#
.SYNOPSIS
Build and package a Windows portable Nomder release.

.EXAMPLE
.\scripts\package_windows.ps1

Builds the native Release single-file executable used by development, plus the
Windows packaged thin host and companion library. Verifies the GUI subsystem
and embedded icon, then writes a named archive and SHA-256 sidecar under dist/.
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

if ($PSVersionTable.PSVersion.Major -lt 7) {
    $pwsh = Get-Command pwsh -ErrorAction SilentlyContinue
    if (-not $pwsh) {
        throw 'PowerShell 7 is required. Install pwsh, then rerun .\scripts\package_windows.ps1'
    }
    $forward = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $PSCommandPath)
    if ($SkipBuild) { $forward += '-SkipBuild' }
    & $pwsh.Source @forward
    exit $LASTEXITCODE
}

function Resolve-Cargo {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if ($cargo) { return $cargo.Source }
    $fallback = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (Test-Path -LiteralPath $fallback -PathType Leaf) { return $fallback }
    throw 'cargo was not found. Install Rust with rustup, then rerun this script.'
}

function Resolve-SevenZip {
    $command = Get-Command 7z -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    foreach ($hint in @(
        (Join-Path $env:ProgramFiles '7-Zip\7z.exe'),
        (Join-Path ${env:ProgramFiles(x86)} '7-Zip\7z.exe'),
        'D:\Program Files\7-Zip\7z.exe'
    )) {
        if ($hint -and (Test-Path -LiteralPath $hint -PathType Leaf)) { return $hint }
    }
    return $null
}

function Get-PackageArch {
    $rustc = Get-Command rustc -ErrorAction SilentlyContinue
    if (-not $rustc) {
        $fallback = Join-Path $env:USERPROFILE '.cargo\bin\rustc.exe'
        if (Test-Path -LiteralPath $fallback -PathType Leaf) {
            $env:PATH = "$(Split-Path -Parent $fallback);$env:PATH"
            $rustc = Get-Command rustc -ErrorAction SilentlyContinue
        }
    }
    if (-not $rustc) { throw 'rustc was not found. Install Rust with rustup, then rerun this script.' }
    $hostLine = (& $rustc.Source -vV | Select-String -Pattern '^host:\s+(\S+)').Matches.Groups[1].Value
    switch ($hostLine) {
        'x86_64-pc-windows-msvc' { return 'x64' }
        'aarch64-pc-windows-msvc' { return 'arm64' }
        default { throw "Unsupported Windows Rust host: $hostLine" }
    }
}

$root = (Get-Item -LiteralPath (Split-Path -Parent $PSScriptRoot)).FullName
Set-Location $root

$cargo = Resolve-Cargo
$env:PATH = "$(Split-Path -Parent $cargo);$env:PATH"
$version = [regex]::Match((Get-Content -LiteralPath 'Cargo.toml' -Raw), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if (-not $version) { throw 'Missing workspace version in Cargo.toml' }
$arch = Get-PackageArch
$packageName = "Nomder-$version-Windows-$arch"
$dist = Join-Path $root 'dist'
$stage = Join-Path $dist $packageName

Write-Host "Packaging $packageName" -ForegroundColor Cyan

$targetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
if (-not $SkipBuild) {
    & (Join-Path $root 'bootstrap.ps1')
    if ($LASTEXITCODE -ne 0) { throw 'bootstrap.ps1 failed' }
    $cargoHome = Join-Path $env:USERPROFILE '.cargo'
    $remap = @(
        "--remap-path-prefix=$root=nomder",
        "--remap-path-prefix=$cargoHome=cargo"
    ) -join ([char]0x1f)
    $previousEncoded = $env:CARGO_ENCODED_RUSTFLAGS
    if ($previousEncoded) {
        $env:CARGO_ENCODED_RUSTFLAGS = "$previousEncoded$([char]0x1f)$remap"
    } else {
        $env:CARGO_ENCODED_RUSTFLAGS = $remap
    }
    try {
        & cargo build --locked --release -p nomder-win-host
        if ($LASTEXITCODE -ne 0) { throw 'Windows thin host build failed' }
    } finally {
        if ($null -eq $previousEncoded -or $previousEncoded -eq '') {
            Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
        } else {
            $env:CARGO_ENCODED_RUSTFLAGS = $previousEncoded
        }
    }
}

$oneFile = Join-Path $targetRoot 'release\nomder.exe'
$hostExe = Join-Path $targetRoot 'release\nomder-host.exe'
$library = Join-Path $targetRoot 'release\nomder.dll'
$ico = Join-Path $root 'assets\nomder.ico'
if (-not (Test-Path -LiteralPath $oneFile -PathType Leaf)) {
    throw "Release executable was not found: $oneFile"
}
if (-not (Test-Path -LiteralPath $hostExe -PathType Leaf)) {
    throw "Windows thin host was not found: $hostExe"
}
if (-not (Test-Path -LiteralPath $library -PathType Leaf)) {
    throw "Windows companion library was not found: $library"
}
if (-not (Test-Path -LiteralPath $ico -PathType Leaf)) {
    throw "Nomder icon was not found: $ico"
}

$python = Get-Command python -ErrorAction SilentlyContinue
if ($python) {
    & $python.Source (Join-Path $root 'tests\verify-windows-icon.py') $oneFile --arch $arch
    if ($LASTEXITCODE -ne 0) { throw 'Windows executable icon or architecture check failed' }
    & $python.Source (Join-Path $root 'tests\verify-windows-icon.py') $hostExe --arch $arch
    if ($LASTEXITCODE -ne 0) { throw 'Windows thin host icon or architecture check failed' }
} else {
    Write-Warning 'python was not found; skipped tests/verify-windows-icon.py'
}

if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item -LiteralPath $hostExe -Destination (Join-Path $stage 'nomder.exe')
Copy-Item -LiteralPath $library, $ico, (Join-Path $root 'README.md') -Destination $stage
if (Test-Path -LiteralPath (Join-Path $root 'LICENSE') -PathType Leaf) {
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $stage
}

$sevenZip = Resolve-SevenZip
if ($sevenZip) {
    $archive = Join-Path $dist "$packageName.7z"
    if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive -Force }
    & $sevenZip a -t7z -mx=9 $archive (Join-Path $stage '*') | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "7z failed to create $archive" }
    & $sevenZip t $archive | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "7z integrity check failed: $archive" }
} else {
    $archive = Join-Path $dist "$packageName.zip"
    if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive -Force }
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $archive -Force
}

$hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
$sidecar = "$archive.sha256"
Set-Content -LiteralPath $sidecar -Value "$hash  $([IO.Path]::GetFileName($archive))" -Encoding ascii
$item = Get-Item -LiteralPath $archive
Write-Host "$($item.Name): $($item.Length) bytes, SHA256 $hash" -ForegroundColor Green
Write-Host "Staged folder: $stage"
Write-Host "Package: $archive"
Write-Host "Checksum: $sidecar"
