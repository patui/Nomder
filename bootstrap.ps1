param([switch] $ResizeDiagnostics, [switch] $PrepareOnly)

$ErrorActionPreference = 'Stop'
# Check Git exit codes explicitly, including expected failures on a fresh checkout.
$PSNativeCommandUseErrorActionPreference = $false
Set-Location $PSScriptRoot
$lock = @(Get-Content -LiteralPath 'patches/rune.lock')
if ($lock.Count -ne 4) { throw 'Invalid Rune source lock' }
$rev, $path, $base, $patched = $lock
$patch = Join-Path $PSScriptRoot 'patches/rune-leading-ascii-bidi.patch'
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

$blob = Invoke-Git -C deps/rune hash-object "--path=$path" $path
if ($status.Count -eq 1 -and $status[0] -ceq " M $path" -and $blob -ceq $patched) {
    # Exactly Nomder's already-applied patch, without staged or other changes.
} elseif ($status.Count -eq 0 -and $blob -ceq $base) {
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error $patch
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error $patch
    if ((Invoke-Git -C deps/rune hash-object "--path=$path" $path) -cne $patched) {
        Refuse-Rune 'patch output did not match the lock'
    }
} else {
    Refuse-Rune 'dirty or different from the exact Nomder patch'
}

if ($PrepareOnly) { return }
$cargoArgs = @('build', '--locked', '--release')
if ($ResizeDiagnostics) { $cargoArgs += @('--features', 'rune/frame-profile') }
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }

Copy-Item -LiteralPath 'assets/nomder.ico' -Destination 'target/release/nomder.ico' -Force
