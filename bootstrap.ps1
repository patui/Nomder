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


# Find highlight geometry (#298): independent outermost source overlay.
$script:findOverlay = [ordered]@{}
$findPresent = 0
foreach ($line in (Get-Content -LiteralPath 'patches/rune-find-highlight-index.lock')) {
    $fields = @($line -csplit "`t")
    if ($fields.Count -ne 3 -or $fields[0] -cnotin @('crates/rune-kit-core/src/markdown.rs','crates/rune-kit-core/src/markdown/builder.rs','crates/rune-kit-core/src/markdown/highlight.rs','crates/rune-kit-core/src/markdown/render/inline.rs') -or
        $fields[1] -cnotmatch '^[0-9a-f]{40}$' -or $fields[2] -cnotmatch '^[0-9a-f]{40}$' -or $fields[1] -ceq $fields[2] -or $script:findOverlay.Contains($fields[0])) {
        Refuse-Rune 'invalid Find highlight overlay lock entry'
    }
    $findPath = $fields[0]
    $file = Get-Item -LiteralPath "deps/rune/$findPath" -Force -ErrorAction SilentlyContinue
    if ($null -eq $file -or $file -isnot [System.IO.FileInfo] -or ($file.Attributes -band [System.IO.FileAttributes]::ReparsePoint)) {
        Refuse-Rune "modified source $findPath"
    }
    $blob = Invoke-Git -C deps/rune hash-object "--path=$findPath" $findPath
    if ($blob -ceq $fields[2]) { $findPresent++ }
    $pristine = Invoke-Git -C deps/rune rev-parse "HEAD:$findPath"
    $script:findOverlay[$findPath] = [pscustomobject]@{Before=$fields[1]; After=$fields[2]; Extra=($pristine -ceq $fields[1])}
}
if ($script:findOverlay.Count -ne 4) { Refuse-Rune 'incomplete Find highlight overlay lock' }
if ($findPresent -ne 0 -and $findPresent -ne $script:findOverlay.Count) {
    Refuse-Rune 'only part of the Find highlight overlay is applied'
}
$script:findReady = $findPresent -eq $script:findOverlay.Count
$script:findNormalize = $script:findReady

# Preview table borders (#130): final overlay. Present the prerequisite blobs to
# the existing verifier without rewriting an already prepared dependency tree.
$script:borderOverlay = [ordered]@{}
$borderPresent = 0
foreach ($line in (Get-Content -LiteralPath 'patches/rune-preview-table-borders.lock')) {
    $fields = @($line -csplit "`t")
    if ($fields.Count -ne 3 -or $fields[0] -cnotin @('crates/rune-kit-core/src/markdown/table.rs','crates/rune-kit-core/src/markdown/table/rows.rs') -or
        $fields[1] -cnotmatch '^[0-9a-f]{40}$' -or $fields[2] -cnotmatch '^[0-9a-f]{40}$' -or $script:borderOverlay.Contains($fields[0])) {
        Refuse-Rune 'invalid Preview table border lock entry'
    }
    $borderPath = $fields[0]
    $file = Get-Item -LiteralPath "deps/rune/$borderPath" -Force -ErrorAction SilentlyContinue
    if ($null -eq $file -or $file -isnot [System.IO.FileInfo] -or ($file.Attributes -band [System.IO.FileAttributes]::ReparsePoint)) {
        Refuse-Rune "modified source $borderPath"
    }
    $blob = Invoke-Git -C deps/rune hash-object "--path=$borderPath" $borderPath
    if ($blob -ceq $fields[2]) { $borderPresent++ }
    $script:borderOverlay[$borderPath] = [pscustomobject]@{Before=$fields[1]; After=$fields[2]}
}
if ($script:borderOverlay.Count -ne 2) { Refuse-Rune 'incomplete Preview table border lock' }
if ($borderPresent -ne 0 -and $borderPresent -ne $script:borderOverlay.Count) {
    Refuse-Rune 'only part of the Preview table border overlay is applied'
}
$script:borderReady = $borderPresent -eq $script:borderOverlay.Count
$script:borderNormalize = $script:borderReady
function Invoke-Git {
    $gitArgs = @($args)
    & git @gitArgs | ForEach-Object {
        $value = $_
        $hide = $false
        if (@($gitArgs).Count -eq 5 -and $gitArgs[0] -ceq '-C' -and $gitArgs[1] -ceq 'deps/rune' -and $gitArgs[2] -ceq 'hash-object') {
            $sourceKey = [string]$gitArgs[4]
            if ($script:findNormalize -and $script:findOverlay.Contains($sourceKey) -and $value -ceq $script:findOverlay[$sourceKey].After) {
                $value = $script:findOverlay[$sourceKey].Before
            }
            if ($script:borderNormalize -and $script:borderOverlay.Contains($sourceKey) -and $value -ceq $script:borderOverlay[$sourceKey].After) {
                $value = $script:borderOverlay[$sourceKey].Before
            }
        } elseif (@($gitArgs).Count -ge 3 -and $gitArgs[0] -ceq '-C' -and $gitArgs[1] -ceq 'deps/rune' -and $gitArgs[2] -ceq 'status') {
            if ($script:borderNormalize -and $value -ceq ' M crates/rune-kit-core/src/markdown/table/rows.rs') { $hide = $true }
            if ($script:findNormalize) {
                foreach ($path in $script:findOverlay.Keys) {
                    if ($script:findOverlay[$path].Extra -and $value -ceq " M $path") { $hide = $true; break }
                }
            }
        }
        if (!$hide) { $value }
    }
    if ($LASTEXITCODE -ne 0) { throw "Git failed: $args" }
}

$status = @(Invoke-Git -C deps/rune status --porcelain=v1 --untracked-files=all)

# Match the Bash overlay verifier: only this exact new untracked source is
# allowed, and only alongside the complete overlay and prerequisite lock.
$tableNewPath = 'crates/rune-markdown/src/blocks/table_source.rs'
$tableOverlay = [System.Collections.Generic.Dictionary[string,object]]::new([System.StringComparer]::Ordinal)
$tablePresent = 0
$tableNewCount = 0
function Get-TableBlob([string] $Path) {
    $file = Get-Item -LiteralPath "deps/rune/$Path" -Force -ErrorAction SilentlyContinue
    if ($null -eq $file) { return 'absent' }
    if ($file -isnot [System.IO.FileInfo] -or ($file.Attributes -band [System.IO.FileAttributes]::ReparsePoint)) {
        Refuse-Rune "non-regular table source $Path"
    }
    Invoke-Git -C deps/rune hash-object "--path=$Path" $Path
}
foreach ($line in (Get-Content -LiteralPath 'patches/rune-table-structure.lock')) {
    $fields = @($line -csplit "`t")
    if ($fields.Count -ne 3 -or $fields[0] -cnotmatch '^crates/rune-[a-z0-9_/-]+/src/[a-z0-9_/-]+[.]rs$' -or
        $fields[1] -cnotmatch '^(absent|[0-9a-f]{40})$' -or $fields[2] -cnotmatch '^[0-9a-f]{40}$' -or
        $fields[1] -ceq $fields[2] -or $tableOverlay.ContainsKey($fields[0])) {
        Refuse-Rune 'invalid or duplicate table source lock entry'
    }
    $path, $before, $after = $fields
    if ($before -ceq 'absent') {
        if ($path -cne $tableNewPath -or (Invoke-Git -C deps/rune ls-tree HEAD -- $path) -or
            (Invoke-Git -C deps/rune ls-files --stage -- $path)) {
            Refuse-Rune "unexpected tracked or staged new table source $path"
        }
        & git -C deps/rune check-ignore -q -- $path
        if ($LASTEXITCODE -eq 0) { Refuse-Rune "ignored new table source $path" }
        if ($LASTEXITCODE -ne 1) { Refuse-Rune "could not check ignore status of $path" }
        $tableNewCount++
    } elseif ($path -ceq $tableNewPath) {
        Refuse-Rune 'invalid preimage for new table source'
    }
    $blob = Get-TableBlob $path
    if ($blob -ceq $after) { $tablePresent++ }
    $tableOverlay.Add($path, [pscustomobject]@{Before = $before; After = $after; Blob = $blob; InBase = $false})
}
if ($tableNewCount -ne 1 -or $tableOverlay.Count -lt 2) { Refuse-Rune 'incomplete table source lock' }
$tableReady = $tablePresent -eq $tableOverlay.Count
if ($tablePresent -ne 0 -and !$tableReady) { Refuse-Rune 'only part of the table overlay is applied' }

# Verify the whole tree before modifying it. Each patch piece must be either
# fully present or fully absent; only exact known previous blobs may upgrade.
$expected = @()
$ready = @()
$pending = @()
$upgrade = $null
$findIncrementalUpgrade = $null
$tableUpgrade = $null
$staticWindowUpgrade = $null
$emptyCellsUpgrade = $null
$pieces = @()
foreach ($line in $lock[1..($lock.Count - 1)]) {
    $fields = @($line -split "`t")
    if ($fields.Count -ne 4 -or $fields[2] -cnotmatch '^[0-9a-f]{40}$' -or $fields[3] -cnotmatch '^[0-9a-f]{40}$') {
        Refuse-Rune 'invalid source lock entry'
    }
    $piece, $path, $base, $patched = $fields
    $blob = Invoke-Git -C deps/rune hash-object "--path=$path" $path
    if ($tableOverlay.ContainsKey($path)) {
        if ($patched -cne $tableOverlay[$path].Before) { Refuse-Rune "inconsistent table overlay base for $path" }
        $tableOverlay[$path].InBase = $true
        if ($tableReady) { $blob = $patched }
    }
    if ($blob -ceq $patched) {
        $expected += " M $path"
        $ready += $piece
    } elseif ($piece -ceq 'rune-verified-preview-find.patch' -and
              $path -ceq 'crates/rune-kit-core/src/markdown/find.rs' -and
              $blob -ceq '0b63cdb6b5dee0590e71dcb9d2af9d0bf86a48a6' -and $patched -ceq '05a3936ac92a962b4df1225c378c180b152952ac') {
        $expected += " M $path"
        $ready += $piece
        $upgrade = Join-Path $PSScriptRoot 'patches/rune-verified-preview-find-dialect-upgrade.patch'
        $findIncrementalUpgrade = Join-Path $PSScriptRoot 'patches/rune-verified-preview-find-incremental-upgrade.patch'
    } elseif ($piece -ceq 'rune-verified-preview-find.patch' -and
              $path -ceq 'crates/rune-kit-core/src/markdown/find.rs' -and
              $blob -ceq 'd352219da2e7f366c1b32e4647ce4a44bfc59f93' -and $patched -ceq '05a3936ac92a962b4df1225c378c180b152952ac') {
        $expected += " M $path"
        $ready += $piece
        $findIncrementalUpgrade = Join-Path $PSScriptRoot 'patches/rune-verified-preview-find-incremental-upgrade.patch'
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
    } elseif ($piece -ceq 'rune-adaptive-tables.patch' -and
              $path -ceq 'crates/rune-kit-core/src/markdown/table.rs' -and
              $blob -ceq 'b00fbeb5d96ee74942e459d380f6c1720718b246' -and
              $patched -ceq '781e0a963ca0814325551e2ede377feadad1eae1') {
        # Already upgraded table renderer: every row keeps its empty cells.
        $expected += " M $path"
        $ready += $piece
        $emptyCellsUpgrade = Join-Path $PSScriptRoot 'patches/rune-preview-empty-table-cells.patch'
    } elseif ($piece -ceq 'rune-preview-image-placement.patch') {
        # Placement identity is applied after every prerequisite patch (see below).
        if ($blob -ceq $patched) {
            $expected += " M $path"
            $ready += $piece
        } elseif ($blob -cne $base) {
            Refuse-Rune "modified source $path"
        }
    } elseif ($path -ceq 'crates/rune-kit-core/src/markdown/render/blocks/window.rs' -and
              $blob -ceq '223f88877e6b0ee5d212695aa0564030d6132537' -and
              $patched -ceq '018106a0ab5cf3941684926994c9451a9a1653a2') {
        # Already carrying the Preview image placement identity.
        $expected += " M $path"
        $ready += $piece
    } elseif ($blob -ceq $base) {
        $pending += $piece
    } else {
        Refuse-Rune "modified source $path"
    }
    $pieces += [pscustomobject]@{Path = $path; Patched = $patched}
}
foreach ($path in $tableOverlay.Keys) {
    $entry = $tableOverlay[$path]
    if ($entry.InBase) { continue }
    if ($entry.Before -cne 'absent' -and
        (Invoke-Git -C deps/rune rev-parse "HEAD:$path") -cne $entry.Before) {
        Refuse-Rune "inconsistent table overlay base for $path"
    }
    if ($tableReady) {
        $expected += if ($entry.Before -ceq 'absent') { "?? $path" } else { " M $path" }
    } elseif ($entry.Blob -cne $entry.Before) {
        Refuse-Rune "modified table source $path"
    }
}
# Late follow-up patches over files the released lock never touched: the Windows titlebar
# double-click guard and the staged hand-over reveal (#86). An existing checkout already
# carrying the table overlay still receives them.
$latePieces = @('rune-win32-titlebar-dblclick-guard.patch', 'rune-handover-staged-reveal.patch', 'rune-el-child-buffer-reuse.patch', 'rune-win32-startup-font-fallback.patch')
$latePatches = @()
$pendingPieces = @($pending | Sort-Object -Unique)
if ($tableReady -and $pendingPieces.Count -gt 0 -and -not ($pendingPieces | Where-Object { $latePieces -cnotcontains $_ })) {
    foreach ($piece in $pendingPieces) {
        if ($ready -ccontains $piece) { Refuse-Rune "only part of $piece is applied" }
        $latePatches += Join-Path $PSScriptRoot "patches/$piece"
    }
    $pending = @()
}
if ($tableReady -and ($pending.Count -ne 0 -or $null -ne $upgrade -or
    $null -ne $tableUpgrade -or $null -ne $staticWindowUpgrade)) {
    Refuse-Rune 'table overlay with incomplete prerequisite patches'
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
if ($null -ne $findIncrementalUpgrade) {
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error $findIncrementalUpgrade
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error $findIncrementalUpgrade
}
# A fresh or migrated checkout reaches the previously shipped table renderer first;
# upgrade that exact blob so every Preview table row keeps its empty cells.
if ((Invoke-Git -C deps/rune hash-object --path=crates/rune-kit-core/src/markdown/table.rs crates/rune-kit-core/src/markdown/table.rs) -ceq '781e0a963ca0814325551e2ede377feadad1eae1') {
    $emptyCellsPatch = Join-Path $PSScriptRoot 'patches/rune-preview-empty-table-cells.patch'
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error $emptyCellsPatch
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error $emptyCellsPatch
}
if ($latePatches.Count -gt 0) {
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error @latePatches
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error @latePatches
}
# Preview image placement identity (#162): applied last, over the patched window rows.
if ((Invoke-Git -C deps/rune hash-object --path=crates/rune-kit-core/src/markdown/image.rs crates/rune-kit-core/src/markdown/image.rs) -ceq 'b47c946f0ac8234709cfa98ecdc935c8a2be8018') {
    $placementPatch = Join-Path $PSScriptRoot 'patches/rune-preview-image-placement.patch'
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error $placementPatch
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error $placementPatch
}
if (!$tableReady) {
    foreach ($file in $pieces) {
        $path = $file.Path
        if ((Invoke-Git -C deps/rune hash-object "--path=$path" $path) -cne $file.Patched -and -not ($path -ceq 'crates/rune-kit-core/src/markdown/table.rs' -and $file.Patched -ceq '781e0a963ca0814325551e2ede377feadad1eae1' -and (Invoke-Git -C deps/rune hash-object "--path=$path" $path) -ceq 'b00fbeb5d96ee74942e459d380f6c1720718b246') -and -not ($path -ceq 'crates/rune-kit-core/src/markdown/render/blocks/window.rs' -and $file.Patched -ceq '018106a0ab5cf3941684926994c9451a9a1653a2' -and (Invoke-Git -C deps/rune hash-object "--path=$path" $path) -ceq '223f88877e6b0ee5d212695aa0564030d6132537')) {
            Refuse-Rune "patch output did not match the lock for $path"
        }
    }
    $overlay = Join-Path $PSScriptRoot 'patches/rune-table-structure.patch'
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error $overlay
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error $overlay
}
$expected = @()
foreach ($file in $pieces) {
    $path = $file.Path
    $want = $file.Patched
    if ($path -ceq 'crates/rune-kit-core/src/markdown/table.rs' -and $want -ceq '781e0a963ca0814325551e2ede377feadad1eae1') { $want = 'b00fbeb5d96ee74942e459d380f6c1720718b246' }
    if ($path -ceq 'crates/rune-kit-core/src/markdown/render/blocks/window.rs' -and $want -ceq '018106a0ab5cf3941684926994c9451a9a1653a2') { $want = '223f88877e6b0ee5d212695aa0564030d6132537' }
    if ($tableOverlay.ContainsKey($path)) { $want = $tableOverlay[$path].After }
    if ((Invoke-Git -C deps/rune hash-object "--path=$path" $path) -cne $want) {
        Refuse-Rune "patch output did not match the lock for $path"
    }
    $expected += " M $path"
}
foreach ($path in $tableOverlay.Keys) {
    $entry = $tableOverlay[$path]
    if ((Get-TableBlob $path) -cne $entry.After) { Refuse-Rune "table patch output did not match the lock for $path" }
    if (!$entry.InBase) {
        $expected += if ($entry.Before -ceq 'absent') { "?? $path" } else { " M $path" }
    }
}
$status = @(Invoke-Git -C deps/rune status --porcelain=v1 --untracked-files=all)
if ($expected.Count -ne $status.Count -or ($status | Where-Object { $expected -cnotcontains $_ })) {
    Refuse-Rune 'table patch status did not match the lock'
}

# Apply and verify the final Preview table border overlay.
$script:borderNormalize = $false
if (!$script:borderReady) {
    foreach ($path in $script:borderOverlay.Keys) {
        if ((Invoke-Git -C deps/rune hash-object "--path=$path" $path) -cne $script:borderOverlay[$path].Before) {
            Refuse-Rune "patch output did not match the Preview table border base for $path"
        }
    }
    $overlay = Join-Path $PSScriptRoot 'patches/rune-preview-table-borders.patch'
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error $overlay
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error $overlay
}
foreach ($path in $script:borderOverlay.Keys) {
    if ((Invoke-Git -C deps/rune hash-object "--path=$path" $path) -cne $script:borderOverlay[$path].After) {
        Refuse-Rune "patch output did not match the Preview table border lock for $path"
    }
    $borderStatus = " M $path"
    if ($expected -cnotcontains $borderStatus) { $expected += $borderStatus }
}
$status = @(Invoke-Git -C deps/rune status --porcelain=v1 --untracked-files=all)
if ($expected.Count -ne $status.Count -or ($status | Where-Object { $expected -cnotcontains $_ })) {
    Refuse-Rune 'Preview table border patch status did not match the lock'
}

# Apply and verify the last Find highlight overlay.
$script:findNormalize = $false
if (!$script:findReady) {
    foreach ($path in $script:findOverlay.Keys) {
        if ((Invoke-Git -C deps/rune hash-object "--path=$path" $path) -cne $script:findOverlay[$path].Before) {
            Refuse-Rune "patch output did not match the Find highlight base for $path"
        }
    }
    $overlay = Join-Path $PSScriptRoot 'patches/rune-find-highlight-index.patch'
    Invoke-Git -C deps/rune apply --check --ignore-space-change --whitespace=error $overlay
    Invoke-Git -C deps/rune apply --ignore-space-change --whitespace=error $overlay
}
foreach ($path in $script:findOverlay.Keys) {
    if ((Invoke-Git -C deps/rune hash-object "--path=$path" $path) -cne $script:findOverlay[$path].After) {
        Refuse-Rune "patch output did not match the Find highlight lock for $path"
    }
    if ($expected -cnotcontains " M $path") { $expected += " M $path" }
}
$status = @(Invoke-Git -C deps/rune status --porcelain=v1 --untracked-files=all)
if ($expected.Count -ne $status.Count -or ($status | Where-Object { $expected -cnotcontains $_ })) {
    Refuse-Rune 'Find highlight patch status did not match the lock'
}
if ($PrepareOnly) { return }
$cargoArgs = @('build', '--locked', '--release')
if ($ResizeDiagnostics) { $cargoArgs += @('--features', 'rune/frame-profile') }
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }

$cargoHome = Join-Path $env:USERPROFILE '.cargo'
$remap = @(
    "--remap-path-prefix=$PSScriptRoot=nomder",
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

$packaged = Join-Path 'target/release' 'packaged'
New-Item -ItemType Directory -Force -Path $packaged | Out-Null
Copy-Item -LiteralPath 'target/release/nomder-host.exe' -Destination (Join-Path $packaged 'nomder.exe') -Force
Copy-Item -LiteralPath 'target/release/nomder.dll' -Destination (Join-Path $packaged 'nomder.dll') -Force
Copy-Item -LiteralPath 'assets/nomder.ico' -Destination 'target/release/nomder.ico' -Force
Copy-Item -LiteralPath 'assets/nomder.ico' -Destination (Join-Path $packaged 'nomder.ico') -Force
