# Two real DX12 runs on the same monitor. Only the synchronized-resize option changes.
[CmdletBinding()]
param([switch] $SkipBuild)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$envNames = @('RUNE_CPU_FIRST', 'RUNE_RESIZE_SYNC', 'RUNE_GPU_LOG', 'RUNE_FRAME_LOG',
    'WGPU_BACKEND', 'WGPU_ADAPTER_NAME', 'WGPU_DX12_PRESENTATION_SYSTEM',
    'NOMDER_STATE_DIR', 'NOMDER_REMOTE_IMAGES', 'NOMDER_AUTO_SAVE')
$oldEnv = @{}
foreach ($name in $envNames) {
    $oldEnv[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}

Push-Location $root
try {
    if (!$SkipBuild) { & (Join-Path $root 'bootstrap.ps1') -ResizeDiagnostics }
    $exe = Join-Path $root 'target/release/nomder.exe'
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Build Nomder before running this test.' }

    $outDir = Join-Path ([IO.Path]::GetTempPath()) ('nomder-gpu-resize-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $outDir | Out-Null
    $document = Join-Path $outDir 'Welcome.md'
    Copy-Item -LiteralPath (Join-Path $root 'Welcome.md') -Destination $document

    $env:RUNE_CPU_FIRST = '0'
    $env:RUNE_GPU_LOG = '1'
    $env:WGPU_BACKEND = 'dx12'
    Remove-Item Env:WGPU_ADAPTER_NAME -ErrorAction SilentlyContinue
    $env:WGPU_DX12_PRESENTATION_SYSTEM = 'visual'
    $env:NOMDER_REMOTE_IMAGES = '0'
    $env:NOMDER_AUTO_SAVE = '0'

    $counts = @{}
    foreach ($run in @(@{Name = 'baseline'; Sync = '0'}, @{Name = 'synchronized'; Sync = '1'})) {
        $label = $run.Name
        $frameLog = Join-Path $outDir "$label.jsonl"
        $gpuLog = Join-Path $outDir "$label-gpu.txt"
        $env:RUNE_RESIZE_SYNC = $run.Sync
        $env:RUNE_FRAME_LOG = $frameLog
        $env:NOMDER_STATE_DIR = Join-Path $outDir "$label-state"
        Write-Host "[$label] Wait for the document, drag right/bottom/left edges and a corner several times, then close this window."
        $proc = Start-Process -FilePath $exe -ArgumentList ('"' + $document + '"') -RedirectStandardError $gpuLog -Wait -PassThru
        if ($proc.ExitCode -ne 0) { throw "Nomder exited with $($proc.ExitCode). Logs: $outDir" }
        if (!(Test-Path -LiteralPath $frameLog -PathType Leaf)) {
            throw "No frame log. Rebuild without -SkipBuild. Logs: $outDir"
        }
        $presented = 0
        $syncFrames = 0
        foreach ($line in [IO.File]::ReadLines($frameLog)) {
            if ([string]::IsNullOrWhiteSpace($line)) { continue }
            $frame = $line | ConvertFrom-Json
            $presented++
            if ($frame.loop_why -eq 'drag resize sync') { $syncFrames++ }
        }
        $counts[$label] = $syncFrames
        Write-Host "[$label] Recorded frames: $presented; synchronized resize frames: $syncFrames"
        Get-Content -LiteralPath $gpuLog | Select-String -Pattern 'surface draws with' |
            Select-Object -First 2 | ForEach-Object { Write-Host $_.Line }
        if ($presented -eq 0) { throw "Frame log is empty. Logs: $outDir" }
    }

    Write-Host "Logs: $outDir"
    if ($counts['baseline'] -ne 0 -or $counts['synchronized'] -eq 0) {
        Write-Warning 'Synchronized GPU resize was not verified. Report the frame counts and GPU line; this is not a visual pass.'
        exit 2
    }
    Write-Host 'Both paths recorded. Compare the black band in the two runs; frame counts do not prove a visual fix.'
} finally {
    foreach ($name in $envNames) {
        [Environment]::SetEnvironmentVariable($name, $oldEnv[$name], 'Process')
    }
    Pop-Location
}
