param([switch] $ResizeDiagnostics, [switch] $PrepareOnly)

$ErrorActionPreference = 'Stop'
# Check Git exit codes explicitly, including expected failures on a fresh checkout.
$PSNativeCommandUseErrorActionPreference = $false
Set-Location $PSScriptRoot
$lock = @(Get-Content -LiteralPath 'patches/rune.lock')
if ($lock.Count -lt 2) { throw 'Invalid Rune source lock' }
$rev = $lock[0]
function Invoke-Git { & git @args; if ($LASTEXITCODE -ne 0) { throw "Git failed: $args" } }
function Refuse-Rune([string] $Reason) {
    throw "Unexpected Rune checkout at deps/rune ($Reason); refusing to overwrite local work."
}

if (!(Test-Path -LiteralPath 'deps/rune/.git')) {
    if (Test-Path -LiteralPath 'deps/rune') { Refuse-Rune 'missing Git metadata' }
    New-Item -ItemType Directory -Force deps | Out-Null
    Invoke-Git init deps/rune
    Invoke-Git -C deps/rune remote add origin https://github.com/anomalyco/rune.git
}
$found = & git -C deps/rune rev-parse --verify --quiet HEAD
$status = @(Invoke-Git -C deps/rune status --porcelain=v1 --untracked-files=all)
if ($found -cne $rev) {
    if ($status.Count -ne 0) { Refuse-Rune 'different commit with local changes' }
    & git -C deps/rune cat-file -e "$rev^{commit}" 2>$null
    if ($LASTEXITCODE -ne 0) { Invoke-Git -C deps/rune fetch --depth 1 origin $rev }
    Invoke-Git -C deps/rune checkout --detach $rev
    $status = @(Invoke-Git -C deps/rune status --porcelain=v1 --untracked-files=all)
}

# Verify the whole tree before modifying it. Each patch piece must be either
# fully present or fully absent; only exact known previous blobs may upgrade.
$expected = @()
$ready = @()
$pending = @()
$upgrade = $null
$tableUpgrade = $null
$staticWindowUpgrade = $null
$pieces = @()
foreach ($line in $lock[1..($lock.Count - 1)]) {
    $fields = @($line -split "`t")
    if ($fields.Count -ne 4 -or $fields[2] -cnotmatch '^[0-9a-f]{40}$' -or $fields[3] -cnotmatch '^[0-9a-f]{40}$') {
        Refuse-Rune 'invalid source lock entry'
    }
    $piece, $path, $base, $patched = $fields
    $blob = Invoke-Git -C deps/rune hash-object "--path=$path" $path
    if ($blob -ceq $patched) {
        $expected += " M $path"
        $ready += $piece
    } elseif ($piece -ceq 'rune-verified-preview-find.patch' -and
              $path -ceq 'crates/rune-kit-core/src/markdown/find.rs' -and
              $blob -ceq '0b63cdb6b5dee0590e71dcb9d2af9d0bf86a48a6' -and $patched -ceq 'd352219da2e7f366c1b32e4647ce4a44bfc59f93') {
        $expected += " M $path"
        $ready += $piece
        $upgrade = Join-Path $PSScriptRoot 'patches/rune-verified-preview-find-dialect-upgrade.patch'
    } elseif ($piece -ceq 'rune-adaptive-tables.patch' -and
              $path -ceq 'crates/rune-kit-core/src/markdown/cache.rs' -and
              $blob -ceq '36e39d41162f39444d9cfe21074cb83cb8313bdb') {
        $expected += " M $path"
        $pending += $piece
        $tableUpgrade = Join-Path $PSScriptRoot 'patches/rune-adaptive-tables-upgrade.patch'
    } elseif ($piece -ceq 'rune-adaptive-tables.patch' -and
              $path -ceq 'crates/rune-kit-core/src/markdown.rs' -and
              $blob -ceq '702bedd671c2f104b6c6be111a585c3beac8bcb6' -and
              $patched -ceq '89469af1aa3a2b68c401f8568ea7da417df2c353') {
        $expected += " M $path"
        $ready += $piece
        $staticWindowUpgrade = Join-Path $PSScriptRoot 'patches/rune-adaptive-tables-phase-b-upgrade.patch'
    } elseif ($blob -ceq $base) {
        $pending += $piece
    } else {
        Refuse-Rune "modified source $path"
    }
    $pieces += [pscustomobject]@{Path = $path; Patched = $patched}
}
if ($expected.Count -ne $status.Count -or ($status | Where-Object { $expected -cnotcontains $_ })) {
    Refuse-Rune 'unexpected staged, untracked or modified files'
}
if ($null -ne $tableUpgrade -and $expected -cnotcontains ' M crates/rune-kit-core/src/markdown/find.rs') {
    Refuse-Rune 'only the legacy Rune Find cache is applied'
}
$patches = @()
foreach ($piece in ($pending | Sort-Object -Unique)) {
    if ($ready -ccontains $piece) { Refuse-Rune "only part of $piece is applied" }
    if ($piece -ceq 'rune-adaptive-tables.patch' -and $null -ne $tableUpgrade) {
        $patches += $tableUpgrade
    } else {
        $patches += Join-Path $PSScriptRoot "patches/$piece"
    }
}
if ($null -ne $upgrade) { $patches += $upgrade }
if ($null -ne $staticWindowUpgrade) { $patches += $staticWindowUpgrade }
if ($patches.Count -gt 0) {
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error @patches
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error @patches
}
foreach ($file in $pieces) {
    $path = $file.Path
    if ((Invoke-Git -C deps/rune hash-object "--path=$path" $path) -cne $file.Patched) {
        Refuse-Rune "patch output did not match the lock for $path"
    }
}

if ($PrepareOnly) { return }
$cargoArgs = @('build', '--locked', '--release')
if ($ResizeDiagnostics) { $cargoArgs += @('--features', 'rune/frame-profile') }
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }

Copy-Item -LiteralPath 'assets/nomder.ico' -Destination 'target/release/nomder.ico' -Force
