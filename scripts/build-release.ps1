<#
.SYNOPSIS
    Reproducible release build, PE verification, NSIS Setup packaging, and SHA-256 manifest generator for OppLock.

.PARAMETER DownloadDrivers
    Downloads and SHA-256-verifies ViGEmBus and HidHide from installer/drivers-manifest.json
    and bundles them into the standalone all-in-one Setup .exe.

.PARAMETER SkipTests
    Skips cargo fmt / clippy / test verification gates (e.g. when already run in an earlier CI job).

.PARAMETER SkipInstaller
    Builds and verifies release binaries + SHA256SUMS.txt without invoking makensis.exe.
#>
[CmdletBinding()]
param(
    [switch]$DownloadDrivers,
    [switch]$SkipTests,
    [switch]$SkipInstaller
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$DistDir = Join-Path $RepoRoot 'dist'
$InstallerDir = Join-Path $RepoRoot 'installer'
$CacheDir = Join-Path $InstallerDir 'cache'
$ManifestJsonPath = Join-Path $InstallerDir 'drivers-manifest.json'
$NsiScript = Join-Path $InstallerDir 'OppLock.nsi'

# Extract workspace version from root Cargo.toml
$CargoToml = Get-Content -Path (Join-Path $RepoRoot 'Cargo.toml') -Raw
if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Could not parse workspace version from Cargo.toml"
}

Write-Host "=== OppLock v$Version Release Build ===" -ForegroundColor Cyan

Push-Location $RepoRoot
try {
    # 1. Verification gates
    if (-not $SkipTests) {
        Write-Host "[1/5] Running cargo fmt --check..." -ForegroundColor Yellow
        cargo fmt --check
        if ($LASTEXITCODE -ne 0) { throw "cargo fmt --check failed" }

        Write-Host "[1/5] Running cargo clippy --workspace --all-targets -- -D warnings..." -ForegroundColor Yellow
        cargo clippy --workspace --all-targets -- -D warnings
        if ($LASTEXITCODE -ne 0) { throw "cargo clippy failed" }

        Write-Host "[1/5] Running cargo test --workspace..." -ForegroundColor Yellow
        cargo test --workspace
        if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }
    } else {
        Write-Host "[1/5] Skipping verification tests (-SkipTests)." -ForegroundColor DarkGray
    }

    # 2. Release build
    Write-Host "[2/5] Building release binaries (opplock.exe & opplock-cli.exe)..." -ForegroundColor Yellow
    cargo build --release -p opplock-ui -p opplock-engine
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

    $GuiBin = Join-Path $RepoRoot 'target\release\opplock.exe'
    $CliBin = Join-Path $RepoRoot 'target\release\opplock-cli.exe'
    if (-not (Test-Path $GuiBin)) { throw "Missing built binary: $GuiBin" }
    if (-not (Test-Path $CliBin)) { throw "Missing built binary: $CliBin" }

    # 3. Verify PE metadata & embedded manifest on opplock.exe
    Write-Host "[3/5] Verifying PE metadata, subsystem, and asInvoker manifest..." -ForegroundColor Yellow
    $VerInfo = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($GuiBin)
    if ($VerInfo.ProductName -ne 'OppLock') {
        throw "PE VS_VERSION_INFO ProductName mismatch: expected 'OppLock', got '$($VerInfo.ProductName)'"
    }
    if (-not $VerInfo.FileVersion.StartsWith($Version)) {
        throw "PE VS_VERSION_INFO FileVersion mismatch: expected '$Version.*', got '$($VerInfo.FileVersion)'"
    }

    $PeBytes = [System.IO.File]::ReadAllBytes($GuiBin)
    # Verify PE32+ Optional Header Subsystem == 2 (IMAGE_SUBSYSTEM_WINDOWS_GUI)
    $PeOffset = [BitConverter]::ToInt32($PeBytes, 0x3C)
    $Magic = [BitConverter]::ToUInt16($PeBytes, $PeOffset + 24)
    if ($Magic -ne 0x20B) {
        throw "Expected PE32+ (x64) binary (magic 0x20B), got 0x$($Magic.ToString('X'))"
    }
    $Subsystem = [BitConverter]::ToUInt16($PeBytes, $PeOffset + 24 + 68)
    if ($Subsystem -ne 2) {
        throw "Expected IMAGE_SUBSYSTEM_WINDOWS_GUI (2), got $Subsystem"
    }

    # Verify embedded UTF-8 RT_MANIFEST contains asInvoker and PerMonitorV2
    $AsciiText = [System.Text.Encoding]::UTF8.GetString($PeBytes)
    if ($AsciiText -notmatch 'level="asInvoker"') {
        throw "Embedded RT_MANIFEST missing requestedExecutionLevel asInvoker"
    }
    if ($AsciiText -notmatch 'PerMonitorV2') {
        throw "Embedded RT_MANIFEST missing PerMonitorV2 DPI awareness"
    }
    Write-Host ("      PE OK: ProductName='{0}' Version='{1}' Subsystem=GUI(2) Size={2:N2} MB" -f `
        $VerInfo.ProductName, $VerInfo.FileVersion, ($PeBytes.Length / 1MB)) -ForegroundColor Green

    # Stage release binaries in dist\
    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
    Copy-Item -Force $GuiBin (Join-Path $DistDir 'opplock.exe')
    Copy-Item -Force $CliBin (Join-Path $DistDir 'opplock-cli.exe')

    # 4. Optional driver download + SHA-256 verification + NSIS Setup compilation
    $SetupOut = Join-Path $DistDir "OppLock-$Version-Setup-x64.exe"
    if (-not $SkipInstaller) {
        $NsisArgs = @(
            '/V3',
            "/DAPP_VERSION=$Version",
            "/DBIN_DIR=$DistDir",
            "/DREPO_ROOT=$RepoRoot",
            "/DOUT_FILE=$SetupOut"
        )

        if ($DownloadDrivers) {
            Write-Host "[4/5] Downloading & verifying EV-signed kernel drivers..." -ForegroundColor Yellow
            New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null
            $Manifest = Get-Content -Path $ManifestJsonPath -Raw | ConvertFrom-Json

            foreach ($Entry in @($Manifest.vigembus, $Manifest.hidhide)) {
                $FileName = [System.IO.Path]::GetFileName(($Entry.url -split '\?')[0])
                $DestPath = Join-Path $CacheDir $FileName

                $NeedsDownload = $true
                if (Test-Path $DestPath) {
                    $ExistingHash = (Get-FileHash -Algorithm SHA256 -Path $DestPath).Hash.ToLowerInvariant()
                    if ($ExistingHash -eq $Entry.sha256.ToLowerInvariant()) {
                        Write-Host "      Cached & verified: $FileName" -ForegroundColor Green
                        $NeedsDownload = $false
                    } else {
                        Remove-Item -Force $DestPath
                    }
                }

                if ($NeedsDownload) {
                    Write-Host "      Downloading $($Entry.name) $($Entry.version)..."
                    Invoke-WebRequest -Uri $Entry.url -OutFile $DestPath -UseBasicParsing
                    $ActualHash = (Get-FileHash -Algorithm SHA256 -Path $DestPath).Hash.ToLowerInvariant()
                    if ($ActualHash -ne $Entry.sha256.ToLowerInvariant()) {
                        Remove-Item -Force $DestPath
                        throw "SHA-256 mismatch for $FileName! Expected $($Entry.sha256), got $ActualHash"
                    }
                    Write-Host "      SHA-256 verified: $FileName" -ForegroundColor Green
                }
            }

            $NsisArgs += '/DWITH_DRIVERS'
            $NsisArgs += "/DDRIVER_CACHE_DIR=$CacheDir"
        }

        $Makensis = Get-Command 'makensis.exe' -ErrorAction SilentlyContinue
        if (-not $Makensis) {
            foreach ($Candidate in @('C:\Program Files (x86)\NSIS\makensis.exe', 'C:\Program Files\NSIS\makensis.exe')) {
                if (Test-Path $Candidate) {
                    $Makensis = Get-Item $Candidate
                    break
                }
            }
        }
        if (-not $Makensis) {
            throw "makensis.exe not found. Install NSIS 3 or pass -SkipInstaller."
        }

        Write-Host "[4/5] Building Windows Setup installer via NSIS..." -ForegroundColor Yellow
        & $Makensis.FullName @NsisArgs $NsiScript
        if ($LASTEXITCODE -ne 0) { throw "makensis.exe failed with exit code $LASTEXITCODE" }
        Write-Host "      Built: $SetupOut" -ForegroundColor Green
    } else {
        Write-Host "[4/5] Skipping NSIS installer (-SkipInstaller)." -ForegroundColor DarkGray
    }

    # 5. Generate SHA256SUMS.txt
    Write-Host "[5/5] Writing dist\SHA256SUMS.txt..." -ForegroundColor Yellow
    $Artifacts = @('opplock.exe', 'opplock-cli.exe')
    if (Test-Path $SetupOut) {
        $Artifacts += [System.IO.Path]::GetFileName($SetupOut)
    }

    $Lines = foreach ($Name in $Artifacts) {
        $Full = Join-Path $DistDir $Name
        $Hash = (Get-FileHash -Algorithm SHA256 -Path $Full).Hash.ToLowerInvariant()
        "$Hash  $Name"
    }
    $SumsPath = Join-Path $DistDir 'SHA256SUMS.txt'
    [System.IO.File]::WriteAllLines($SumsPath, $Lines, (New-Object System.Text.UTF8Encoding($false)))

    Write-Host "=== Release Complete ===" -ForegroundColor Green
    Get-Content $SumsPath
} finally {
    Pop-Location
}
