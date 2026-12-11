param(
    [string]$Repo = "TheMille-Dev/WebUntis-MCP",
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\WebUntisMCP",
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"

$asset = "webuntis-timetable-mcp-x86_64-pc-windows-msvc.zip"
$exeName = "webuntis-timetable-mcp.exe"
$baseUrl = "https://github.com/$Repo/releases/latest/download"
$configDir = Join-Path $env:APPDATA "webuntis-timetable-mcp"
$envFile = Join-Path $configDir ".env"
$targetExe = Join-Path $InstallDir $exeName

if ($DryRun) {
    Write-Host "Dry run - would:"
    Write-Host "  Download $baseUrl/$asset and SHA256SUMS, verify the checksum"
    Write-Host "  Install $targetExe"
    Write-Host "  Create $envFile from the template if it does not exist"
    Write-Host "  Restrict $envFile to the current user (icacls)"
    Write-Host "  Add $InstallDir to the user PATH if missing"
    exit 0
}

$tempDir = Join-Path $env:TEMP ("webuntis-mcp-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tempDir | Out-Null
try {
    $archivePath = Join-Path $tempDir $asset
    $sumsPath = Join-Path $tempDir "SHA256SUMS"
    Write-Host "Downloading $asset ..."
    Invoke-WebRequest -Uri "$baseUrl/$asset" -OutFile $archivePath
    Invoke-WebRequest -Uri "$baseUrl/SHA256SUMS" -OutFile $sumsPath

    $expected = $null
    foreach ($line in Get-Content $sumsPath) {
        $parts = $line -split '\s+', 2
        if ($parts.Count -eq 2 -and $parts[1].Trim() -eq $asset) {
            $expected = $parts[0].Trim()
        }
    }
    if (-not $expected -or $expected.Length -ne 64) {
        throw "No valid checksum was published for $asset."
    }
    $actual = (Get-FileHash -Algorithm SHA256 -Path $archivePath).Hash.ToLowerInvariant()
    if ($actual -ne $expected.ToLowerInvariant()) {
        throw "Checksum verification failed."
    }
    Write-Host "Checksum OK."

    Expand-Archive -Path $archivePath -DestinationPath $tempDir -Force
    $downloadedExe = Join-Path $tempDir $exeName
    if (-not (Test-Path $downloadedExe)) {
        throw "Archive did not contain $exeName."
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    Copy-Item -Path $downloadedExe -Destination $targetExe -Force
    Write-Host "Installed $targetExe"

    New-Item -ItemType Directory -Path $configDir -Force | Out-Null
    if (-not (Test-Path $envFile)) {
        $template = @'
# Fill in your WebUntis settings here (all four lines are required).
# How to find them: open WebUntis in your browser and log in.
#   WEBUNTIS_SERVER_BASE = address bar up to /WebUntis, e.g.
#     https://<school>.webuntis.com/WebUntis
#   WEBUNTIS_SCHOOL = "school" value in the login URL (?school=...), case-sensitive
#   WEBUNTIS_USER / WEBUNTIS_PASSWORD = your normal WebUntis login
WEBUNTIS_SERVER_BASE=https://<your-school>.webuntis.com/WebUntis
WEBUNTIS_SCHOOL=<school-name>
WEBUNTIS_USER=<your-username>
WEBUNTIS_PASSWORD=<your-password>
'@
        Set-Content -Path $envFile -Value $template -Encoding utf8
        Write-Host "Created $envFile - fill in your settings there."
    }
    & icacls $envFile /inheritance:r /grant:r "$([System.Security.Principal.WindowsIdentity]::GetCurrent().Name):F" | Out-Null

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($userPath -split ';') -notcontains $InstallDir) {
        $newPath = if ([string]::IsNullOrEmpty($userPath)) { $InstallDir } else { "$userPath;$InstallDir" }
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        Write-Host "Added $InstallDir to your user PATH (restart your terminal/agent)."
    }

    Write-Host "Done. Point your MCP client at $targetExe (see README for config examples)."
}
finally {
    Remove-Item -Path $tempDir -Recurse -Force -ErrorAction SilentlyContinue
}
