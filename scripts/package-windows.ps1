<#
    Packages standalone Windows release artifacts with platform-qualified names.

    Outputs:
      - Nano-Installer-<version>-windows-x64.exe (+ .sha256)
      - nano-installer-cli-<version>-windows-x64.exe (+ .sha256)
      - lzma-stub-native.exe
      - zlib-stub-native.exe
      - uninst-stub-native.exe
      - SHA256SUMS.txt

    Usage:
      .\scripts\package-windows.ps1
      .\scripts\package-windows.ps1 -Toolchain 1.100.1 -Output dist
      .\scripts\package-windows.ps1 -SkipBuild -Output dist
#>
param(
    [string]$Arch = "x64",
    [string]$Output = "dist",
    [string]$Toolchain = "stable",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$archLabel = switch ($Arch.ToLowerInvariant()) {
    "x64" { "x64" }
    "x86_64" { "x64" }
    "amd64" { "x64" }
    default { throw "Unsupported Windows architecture: $Arch" }
}

$repoRoot = Split-Path -Parent $PSScriptRoot
function Resolve-RepoPath([string]$Path) {
    if ([System.IO.Path]::IsPathRooted($Path)) { return $Path }
    return (Join-Path $repoRoot $Path)
}

$versionLine = Get-Content -LiteralPath (Join-Path $repoRoot "Cargo.toml") -Encoding UTF8 |
    Where-Object { $_ -match '^version\s*=\s*"' } |
    Select-Object -First 1
if (-not $versionLine) {
    throw "Cargo.toml has no workspace version"
}
$version = [regex]::Match($versionLine, '"([^"]+)"').Groups[1].Value

if (-not $SkipBuild) {
    & (Join-Path $PSScriptRoot "build.ps1") -Toolchain $Toolchain
}

$releaseDir = Join-Path $repoRoot "target/release"
$outputDir = Resolve-RepoPath $Output
New-Item -ItemType Directory -Force -Path $outputDir | Out-Null

$guiName = "Nano-Installer-$version-windows-$archLabel.exe"
$cliName = "nano-installer-cli-$version-windows-$archLabel.exe"

$stagingMap = @(
    @{ Source = Join-Path $releaseDir "nano-installer-gui-x64.exe"; Name = $guiName; WritePerFileSha = $true },
    @{ Source = Join-Path $releaseDir "nano-installer-native-x64.exe"; Name = $cliName; WritePerFileSha = $true },
    @{ Source = Join-Path $releaseDir "stubs/lzma-stub-native.exe"; Name = "lzma-stub-native.exe"; WritePerFileSha = $false },
    @{ Source = Join-Path $releaseDir "stubs/zlib-stub-native.exe"; Name = "zlib-stub-native.exe"; WritePerFileSha = $false },
    @{ Source = Join-Path $releaseDir "stubs/uninst-stub-native.exe"; Name = "uninst-stub-native.exe"; WritePerFileSha = $false }
)

function Invoke-WithRetry {
    param(
        [scriptblock]$Action,
        [string]$Description,
        [int]$MaxAttempts = 6,
        [int]$DelayMs = 500
    )

    for ($attempt = 1; $attempt -le $MaxAttempts; $attempt++) {
        try {
            return (& $Action)
        }
        catch {
            if ($attempt -eq $MaxAttempts) {
                throw "$Description failed after $MaxAttempts attempts: $($_.Exception.Message)"
            }
            Start-Sleep -Milliseconds ($DelayMs * $attempt)
        }
    }
}

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$summaryLines = New-Object System.Collections.Generic.List[string]

foreach ($entry in $stagingMap) {
    $sourcePath = $entry.Source
    if (-not (Test-Path -LiteralPath $sourcePath -PathType Leaf)) {
        throw "Missing built artifact: $sourcePath"
    }
    $destPath = Join-Path $outputDir $entry.Name
    Invoke-WithRetry -Description "Copy $($entry.Name)" -Action {
        Copy-Item -LiteralPath $sourcePath -Destination $destPath -Force
    } | Out-Null

    $digest = Invoke-WithRetry -Description "Hash $($entry.Name)" -Action {
        (Get-FileHash -LiteralPath $destPath -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    $line = "$digest  $($entry.Name)"
    $summaryLines.Add($line)

    if ($entry.WritePerFileSha) {
        $shaPath = "$destPath.sha256"
        [System.IO.File]::WriteAllText($shaPath, "$line`n", $utf8NoBom)
    }
}

$sumsPath = Join-Path $outputDir "SHA256SUMS.txt"
[System.IO.File]::WriteAllText($sumsPath, (($summaryLines -join "`n") + "`n"), $utf8NoBom)

foreach ($line in $summaryLines) {
    Write-Output $line
}
Write-Output "Windows $archLabel release artifacts staged in $outputDir"
