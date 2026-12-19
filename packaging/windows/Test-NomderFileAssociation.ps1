[CmdletBinding()]
param([switch]$RegistryRoundTrip)
$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot 'Set-NomderFileAssociation.ps1'
$testDir = Join-Path ([IO.Path]::GetTempPath()) ('Nomder 关联 ' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $testDir | Out-Null
$testExe = Join-Path $testDir 'nomder.exe'
try {
    $plan = & $script -Mode Plan -Executable $testExe | ConvertFrom-Json
    if ($plan.scope -ne 'CurrentUser' -or $plan.changesDefault -ne $false) { throw 'Unexpected association scope.' }
    if (($plan.extensions -join ',') -ne '.md,.markdown,.mdown') { throw 'Wrong extension set.' }
    if ($plan.command -cne ('"{0}" "%1"' -f $testExe)) { throw 'Executable or document path is not quoted.' }
    Write-Output 'PASS: Windows association plan, extensions and quoting.'
    if (-not $RegistryRoundTrip) { return }
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'RegistryRoundTrip requires Windows.' }

    # Do not overwrite a real installation: run this only in a disposable Windows account.
    $root = [Microsoft.Win32.RegistryKey]::OpenBaseKey(
        [Microsoft.Win32.RegistryHive]::CurrentUser,[Microsoft.Win32.RegistryView]::Registry64)
    function Registry-Value([string]$Path,[string]$Name) {
        $key=$root.OpenSubKey($Path)
        if ($null -eq $key) { return }
        try { $key.GetValue($Name) } finally { $key.Dispose() }
    }
    foreach ($k in @('Software\Classes\Nomder.Markdown','Software\Classes\Applications\nomder.exe','Software\Nomder\Capabilities')) {
        $existing = $root.OpenSubKey($k)
        if ($null -ne $existing) { $existing.Dispose(); throw 'Nomder is already registered; use a clean Windows test account.' }
    }
    if (Registry-Value 'Software\RegisteredApplications' 'Nomder') { throw 'Nomder is already registered.' }
    # The registration test never runs this placeholder.
    [IO.File]::WriteAllText($testExe, 'Fixture; not a runnable binary.')
    $defaultsBefore = @{}
    foreach ($ext in $plan.extensions) {
        $defaultsBefore[$ext] = Registry-Value "Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$ext\UserChoice" 'ProgId'
    }
    try {
        & $script -Mode Register -Executable $testExe
        $cmd = Registry-Value 'Software\Classes\Nomder.Markdown\shell\open\command' ''
        if ($cmd -cne $plan.command) { throw 'Registered open command differs from the tested plan.' }
        if ((Registry-Value 'Software\RegisteredApplications' 'Nomder') -ne 'Software\Nomder\Capabilities') { throw 'Application was not registered for Default apps.' }
        foreach ($ext in $plan.extensions) {
            if ((Registry-Value 'Software\Nomder\Capabilities\FileAssociations' $ext) -ne $plan.progId) { throw "Capability missing for $ext." }
            $owp=$root.OpenSubKey("Software\Classes\$ext\OpenWithProgids")
            if ($null -eq $owp) { throw "Open with registration missing for $ext." }
            try { if ($owp.GetValueNames() -notcontains $plan.progId) { throw "Open with entry missing for $ext." } } finally { $owp.Dispose() }
        }
    } finally { & $script -Mode Unregister -Executable $testExe }
    if (Registry-Value 'Software\Classes\Nomder.Markdown\shell\open\command' '') { throw 'Unregister failed.' }
    foreach ($ext in $plan.extensions) {
        $value = Registry-Value "Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$ext\UserChoice" 'ProgId'
        if ($value -ne $defaultsBefore[$ext]) { throw "User default unexpectedly changed for $ext." }
    }
    $root.Dispose()
    Write-Output 'PASS: register, verify and unregister without changing file defaults.'
} finally { Remove-Item -LiteralPath $testDir -Recurse -Force }
