# Registers Nomder as an available Markdown opener for the current Windows user.
# Does not set a default application, edit UserChoice, or require elevation.
[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet('Register','Unregister','Plan')]
    [string]$Mode = 'Register',
    [string]$Executable = (Join-Path $PSScriptRoot '..\..\target\release\nomder.exe')
)

$ErrorActionPreference = 'Stop'
$exe = [IO.Path]::GetFullPath($Executable)
if ([IO.Path]::GetFileName($exe) -ine 'nomder.exe' -or $exe.Contains('"') -or $exe.Contains('%') -or $exe -match '[\r\n]') {
    throw 'Specify the full path to a file named nomder.exe. The path cannot contain quotes, percent signs or line breaks.'
}
$progId = 'Nomder.Markdown'
$extensions = @('.md', '.markdown', '.mdown')
$classes = 'Software\Classes'
$progKey = "$classes\$progId"
$appKey = "$classes\Applications\nomder.exe"
$capKey = 'Software\Nomder\Capabilities'
$registeredKey = 'Software\RegisteredApplications'
$openCommand = '"{0}" "%1"' -f $exe
$ico = Join-Path ([IO.Path]::GetDirectoryName($exe)) 'nomder.ico'
$icon = if ([IO.File]::Exists($ico)) { '"{0}",0' -f $ico } else { '"{0}",0' -f $exe }

if ($Mode -eq 'Plan') {
    [pscustomobject]@{
        scope = 'CurrentUser'
        progId = $progId
        extensions = $extensions
        command = $openCommand
        changesDefault = $false
    } | ConvertTo-Json -Compress
    return
}
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw 'Register and Unregister are supported only on Windows.'
}
if ($Mode -eq 'Register' -and -not [IO.File]::Exists($exe)) {
    throw "Nomder executable not found: $exe"
}
if (-not $PSCmdlet.ShouldProcess('Current Windows user', "$Mode Nomder Markdown file association")) { return }

# Both native ARM64 and emulated tools write the same 64-bit registry view.
$base = [Microsoft.Win32.RegistryKey]::OpenBaseKey(
    [Microsoft.Win32.RegistryHive]::CurrentUser,
    [Microsoft.Win32.RegistryView]::Registry64)
try {
    function Write-Value([string]$Path, [string]$Name, $Value,
        [Microsoft.Win32.RegistryValueKind]$Kind = [Microsoft.Win32.RegistryValueKind]::String) {
        $key = $base.CreateSubKey($Path)
        try { $key.SetValue($Name, $Value, $Kind) } finally { $key.Dispose() }
    }
    function Read-Value([string]$Path, [string]$Name) {
        $key = $base.OpenSubKey($Path)
        if ($null -eq $key) { return }
        try { $key.GetValue($Name) } finally { $key.Dispose() }
    }
    function Remove-Value([string]$Path, [string]$Name) {
        $key = $base.OpenSubKey($Path, $true)
        if ($null -eq $key) { return }
        try { $key.DeleteValue($Name, $false) } finally { $key.Dispose() }
    }
    if ($Mode -eq 'Register') {
        Write-Value $progKey '' 'Nomder Markdown document'
        Write-Value "$progKey\DefaultIcon" '' $icon
        Write-Value "$progKey\shell\open\command" '' $openCommand
        Write-Value $appKey 'FriendlyAppName' 'Nomder'
        Write-Value "$appKey\shell\open\command" '' $openCommand
        Write-Value $capKey 'ApplicationName' 'Nomder'
        Write-Value $capKey 'ApplicationDescription' 'Read and edit Markdown files.'
        Write-Value $capKey 'ApplicationIcon' $icon
        foreach ($ext in $extensions) {
            Write-Value "$classes\$ext\OpenWithProgids" $progId ([byte[]]@()) ([Microsoft.Win32.RegistryValueKind]::None)
            Write-Value "$appKey\SupportedTypes" $ext ''
            Write-Value "$capKey\FileAssociations" $ext $progId
        }
        Write-Value $registeredKey 'Nomder' $capKey
    } else {
        # Never uninstall a different Nomder copy subsequently registered by this user.
        if ((Read-Value "$progKey\shell\open\command" '') -cne $openCommand) {
            Write-Output 'This executable is not the registered Nomder. No settings changed.'
            return
        }
        foreach ($ext in $extensions) {
            Remove-Value "$classes\$ext\OpenWithProgids" $progId
        }
        if ((Read-Value $registeredKey 'Nomder') -ceq $capKey) { Remove-Value $registeredKey 'Nomder' }
        if ((Read-Value "$appKey\shell\open\command" '') -ceq $openCommand) {
            $base.DeleteSubKeyTree($appKey, $false)
        }
        $base.DeleteSubKeyTree($capKey, $false)
        $base.DeleteSubKeyTree($progKey, $false)
    }
} finally { $base.Dispose() }

# Ask Explorer to refresh its list. A locked-down PowerShell may deny Add-Type;
# registration itself already succeeded in that case.
try {
    if (-not ('NomderAssociationNotify' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class NomderAssociationNotify {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int eventId, uint flags, IntPtr item1, IntPtr item2);
}
'@
    }
    [NomderAssociationNotify]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
} catch { Write-Warning 'Explorer refresh notification unavailable; reopen Explorer if needed.' }

if ($Mode -eq 'Register') {
    Write-Output 'Nomder is registered. Choose it under Open with; the default app was not changed.'
} else {
    Write-Output 'Nomder registration removed. Windows manages any default-app fallback.'
}
