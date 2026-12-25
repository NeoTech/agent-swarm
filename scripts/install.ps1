# Release installation from GitHub Releases and gh attestation verify (docs.github.com).
param(
    [string]$Tag = 'latest',
    [string]$Destination = "$env:USERPROFILE\bin\coor.exe",
    # update: the cli asset over a running coor (coor self-update); no install message (issue #416).
    [ValidateSet('cli', 'worker', 'update')][string]$Kind = 'cli'
)
# All steps are in this function, and the last line starts it: a script that is
# not complete does nothing (issue #649).
function Install-Coor {
$ErrorActionPreference = 'Stop'
$repository = 'NeoTech/agent-swarm'
$tagPattern = '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'

# BEGIN Get-LatestTag (issue #454; cli/src/release_latest_tests.rs runs this function)
# The release page answers with a redirect to .../releases/tag/<tag>, and GitHub does
# not count it in the API rate limit. The API route is only the second source.
function Get-LatestTag {
    param(
        [string]$Page = "https://github.com/$repository/releases/",
        [string]$Api = "https://api.github.com/repos/$repository/releases/latest"
    )
    Add-Type -AssemblyName System.Net.Http
    $handler = New-Object System.Net.Http.HttpClientHandler
    $handler.AllowAutoRedirect = $false
    $client = New-Object System.Net.Http.HttpClient($handler)
    try {
        $client.Timeout = [TimeSpan]::FromSeconds(60)
        $client.DefaultRequestHeaders.UserAgent.ParseAdd('coor-release-installer')
        $why = 'no release tag'
        try {
            $answer = $client.GetAsync("${Page}latest").GetAwaiter().GetResult()
            $code = [int]$answer.StatusCode
            $why = "no release tag (HTTP $code)"
            if ($code -ge 300 -and $code -lt 400 -and $answer.Headers.Location) {
                $location = $answer.Headers.Location.OriginalString
                if ($location.StartsWith("${Page}tag/", [StringComparison]::Ordinal)) {
                    $found = $location.Substring("${Page}tag/".Length)
                    if ($found -cmatch $tagPattern) { return $found }
                }
            }
        } catch { $why = "no answer ($($_.Exception.Message))" }
        [Console]::Error.WriteLine("Note: the release page gave $why. Asking the GitHub API.")
        $answer = $client.GetAsync($Api).GetAwaiter().GetResult()
        $code = [int]$answer.StatusCode
        if ($code -eq 200) {
            return ($answer.Content.ReadAsStringAsync().GetAwaiter().GetResult() | ConvertFrom-Json).tag_name
        }
        $read = {
            param($name)
            $values = $null
            if ($answer.Headers.TryGetValues($name, [ref]$values)) { @($values)[0] }
        }
        $reset = & $read 'x-ratelimit-reset'
        $wait = & $read 'retry-after'
        if (($code -eq 403 -or $code -eq 429) -and ($code -eq 429 -or (& $read 'x-ratelimit-remaining') -eq '0' -or $wait)) {
            $at = $null
            if ($reset -match '^[0-9]+$') { $at = [DateTimeOffset]::FromUnixTimeSeconds([long]$reset) }
            elseif ($wait -match '^[0-9]+$') { $at = [DateTimeOffset]::UtcNow.AddSeconds([long]$wait) }
            $when = 'The reset time is unknown.'
            if ($at) { $when = "It resets at $($at.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'"))." }
            throw "The GitHub API rate limit is reached (HTTP $code, no requests remain for this IP address). $when Name the release now: ./install.ps1 -Tag vX.Y.Z, or coor self-update --to vX.Y.Z."
        }
        throw "Cannot find the latest release (HTTP $code). Try again later, or name the release: ./install.ps1 -Tag vX.Y.Z."
    } finally {
        $client.Dispose()
    }
}
# END Get-LatestTag

if ($Tag -eq 'latest') {
    $Tag = Get-LatestTag
}
if ($Tag -cnotmatch $tagPattern) { throw 'Invalid release tag' }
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
    if (Get-Command gh -ErrorAction SilentlyContinue) { & gh attestation --help *> $null; $ghAttest = ($LASTEXITCODE -eq 0) }
    if ($ghAttest) {
        # The identity has the tag: the build of another release does not pass (issue #649).
        & gh attestation verify $download --repo $repository --cert-identity "https://github.com/$repository/.github/workflows/release.yml@refs/tags/$Tag"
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
    # The caller prints "Updated coor X -> Y".
    if ($Kind -ne 'update') { Write-Output "Installed $Tag to $Destination" }
} finally {
    if ($pending -and (Test-Path $pending)) { Remove-Item $pending -Force }
    Remove-Item $stage -Recurse -Force
}
}

Install-Coor
