param([switch] $ResizeDiagnostics)

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$rev = '60cc4d6173295bc40ed772d48fe60587ee4b1669'
function Invoke-Git { & git @args; if ($LASTEXITCODE -ne 0) { throw "Git failed: $args" } }
New-Item -ItemType Directory -Force deps | Out-Null
if (!(Test-Path deps/rune/.git)) {
    Invoke-Git init deps/rune
    Invoke-Git -C deps/rune remote add origin https://github.com/anomalyco/rune.git
}
$found = & git -C deps/rune rev-parse HEAD 2>$null
if ($found -ne $rev) {
    Invoke-Git -C deps/rune fetch --depth 1 origin $rev
    Invoke-Git -C deps/rune checkout --detach $rev
}
if (& git -C deps/rune status --porcelain) { throw "Rune checkout is dirty" }
$cargoArgs = @('build', '--locked', '--release')
if ($ResizeDiagnostics) { $cargoArgs += @('--features', 'rune/frame-profile') }
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw "Cargo build failed" }

Copy-Item -LiteralPath 'assets/nomder.ico' -Destination 'target/release/nomder.ico' -Force
