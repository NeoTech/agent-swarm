# Release installation from GitHub Releases and gh attestation verify (docs.github.com).
param(
    [string]$Tag = 'latest',
    [string]$Destination = "$env:USERPROFILE\bin\coor.exe",
    [ValidateSet('cli', 'worker')][string]$Kind = 'cli'
)
$ErrorActionPreference = 'Stop'
$repository = 'NeoTech/agent-swarm'
if ($Tag -eq 'latest') {
    $Tag = (Invoke-RestMethod "https://api.github.com/repos/$repository/releases/latest").tag_name
}
if ($Tag -cnotmatch '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$') { throw 'Invalid release tag' }
if ($Kind -eq 'worker') {
    $asset = "coor-worker-$Tag.tar.gz"
} else {
    if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') { throw 'Unsupported platform' }
    $asset = "coor-$Tag-x86_64-pc-windows-msvc.exe"
}
$stage = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString())
New-Item -ItemType Directory $stage | Out-Null
$pending = $null
try {
    $base = "https://github.com/$repository/releases/download/$Tag"
    foreach ($file in @($asset, 'SHA256SUMS')) {
        Invoke-WebRequest "$base/$file" -OutFile (Join-Path $stage $file) -TimeoutSec 120
    }
    $checks = @(Get-Content (Join-Path $stage 'SHA256SUMS') | Where-Object { $_ -cmatch ('^[a-f0-9]{64}  ' + [regex]::Escape($asset) + '$') })
    if ($checks.Count -ne 1) { throw 'Missing or duplicate checksum' }
    $expected = $checks[0].Substring(0, 64)
    $download = Join-Path $stage $asset
    if ((Get-FileHash $download -Algorithm SHA256).Hash.ToLowerInvariant() -cne $expected) { throw 'Checksum check failed' }
    $ghAttest = $false
    # Windows PowerShell 5.1 with 'Stop' turns redirected native stderr into a terminating error.
    # An old gh writes 'unknown command' to stderr, so a throw from the probe also counts as absent.
    if (Get-Command gh -ErrorAction SilentlyContinue) {
        try { & gh attestation --help *> $null; $ghAttest = ($LASTEXITCODE -eq 0) } catch { $ghAttest = $false }
    }
    if ($ghAttest) {
        & gh attestation verify $download --repo $repository --signer-workflow "$repository/.github/workflows/release.yml"
        if ($LASTEXITCODE -ne 0) { throw 'Attestation check failed' }
    } else {
        [Console]::Error.WriteLine('Note: gh is absent or older than 2.49 (no gh attestation). Only the SHA-256 checksum was checked.')
    }
    if ($Kind -eq 'worker') {
        $members = @(& tar -tzf $download)
        if ($LASTEXITCODE -ne 0) { throw 'Cannot read archive' }
        foreach ($member in $members) {
            if ($member -cnotmatch '^\./([a-zA-Z0-9_-]+\.(js|json))?$') { throw 'Unsafe archive path' }
        }
        $types = @(& tar -tvzf $download)
        if ($LASTEXITCODE -ne 0) { throw 'Cannot read archive' }
        foreach ($entry in $types) {
            if ($entry -cnotmatch '^[-d]') { throw 'Unsafe archive entry' }
        }
        if (Test-Path $Destination) { throw 'Bundle destination exists' }
        New-Item -ItemType Directory $Destination | Out-Null
        & tar -xzf $download -C $Destination
        if ($LASTEXITCODE -ne 0) { throw 'Cannot extract archive' }
    } else {
        $Destination = [IO.Path]::GetFullPath($Destination)
        New-Item -ItemType Directory -Force (Split-Path $Destination) | Out-Null
        $pending = "$Destination.$([Guid]::NewGuid()).new"
        Copy-Item $download $pending
        # Windows permits renaming a running image. Keep the old image until exit.
        $backup = "$Destination.$([Guid]::NewGuid()).old"
        if (Test-Path $Destination) { Move-Item $Destination $backup }
        try { Move-Item $pending $Destination } catch {
            if (Test-Path $backup) { Move-Item $backup $Destination }
            throw
        }
        if (Test-Path $backup) { Remove-Item $backup -ErrorAction SilentlyContinue }
    }
    Write-Output "Installed $Tag to $Destination"
} finally {
    if ($pending -and (Test-Path $pending)) { Remove-Item $pending -Force }
    Remove-Item $stage -Recurse -Force
}
