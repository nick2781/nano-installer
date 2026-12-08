param(
    [string]$StubsDirectory = "target/release/stubs"
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$repoRoot = Split-Path -Parent $PSScriptRoot
$targetRoot = Join-Path $repoRoot "target"
$stubs = if ([System.IO.Path]::IsPathRooted($StubsDirectory)) {
    $StubsDirectory
} else {
    Join-Path $repoRoot $StubsDirectory
}
$lzmaStub = Join-Path $stubs "lzma-stub-native.exe"
$zlibStub = Join-Path $stubs "zlib-stub-native.exe"
$sevenZip = Join-Path $repoRoot "tools/7za.exe"
foreach ($file in @($lzmaStub, $zlibStub, $sevenZip)) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
        throw "Backend smoke dependency is missing: $file"
    }
}

$smokeRoot = Join-Path $targetRoot ("backend-smoke-" + [guid]::NewGuid().ToString("N"))
$resolvedTarget = [System.IO.Path]::GetFullPath($targetRoot).TrimEnd('\') + '\'
$resolvedSmoke = [System.IO.Path]::GetFullPath($smokeRoot).TrimEnd('\') + '\'
if (-not $resolvedSmoke.StartsWith($resolvedTarget, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "Backend smoke directory escaped target/: $resolvedSmoke"
}

try {
    $input = Join-Path $smokeRoot "input"
    $nested = Join-Path $input "nested"
    $lzmaOutput = Join-Path $smokeRoot "lzma-output"
    $zlibOutput = Join-Path $smokeRoot "zlib-output"
    $archive7z = Join-Path $smokeRoot "payload.7z"
    $archiveZip = Join-Path $smokeRoot "payload.zip"
    New-Item -ItemType Directory -Path $nested -Force | Out-Null
    [System.IO.File]::WriteAllText(
        (Join-Path $input "root.txt"),
        "nano installer backend smoke",
        [System.Text.UTF8Encoding]::new($false)
    )
    [System.IO.File]::WriteAllBytes((Join-Path $nested "data.bin"), [byte[]](0..255))

    & $sevenZip a -t7z $archive7z (Join-Path $input "*") -mx=5 | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "7z smoke archive creation failed with exit code $LASTEXITCODE"
    }
    Compress-Archive -Path (Join-Path $input "*") -DestinationPath $archiveZip

    function Invoke-StubExtract {
        param(
            [string]$Executable,
            [string]$Archive,
            [string]$OutputDir,
            [string]$Label
        )
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $Executable
        $psi.Arguments = "--extract `"$Archive`" `"$OutputDir`""
        $psi.UseShellExecute = $false
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $psi.CreateNoWindow = $true
        $proc = [System.Diagnostics.Process]::Start($psi)
        try {
            $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
            $stderrTask = $proc.StandardError.ReadToEndAsync()
            if (-not $proc.WaitForExit(60000)) {
                try { $proc.Kill() } catch {}
                throw "$Label stub extraction timed out after 60s"
            }
            # Parameterless WaitForExit flushes redirected streams and populates ExitCode on PS 5.1.
            $proc.WaitForExit()
            $errText = $stderrTask.Result
            $null = $stdoutTask.Result
            if ($proc.ExitCode -ne 0) {
                throw "$Label stub extraction failed with exit code $($proc.ExitCode). stderr: $errText"
            }
        } finally {
            $proc.Dispose()
        }
    }

    Write-Output "Running LZMA stub extraction smoke test..."
    Invoke-StubExtract -Executable $lzmaStub -Archive $archive7z -OutputDir $lzmaOutput -Label "LZMA"
    Write-Output "Running zlib stub extraction smoke test..."
    Invoke-StubExtract -Executable $zlibStub -Archive $archiveZip -OutputDir $zlibOutput -Label "zlib"

    foreach ($relative in @("root.txt", "nested\data.bin")) {
        $sourceHash = (Get-FileHash (Join-Path $input $relative) -Algorithm SHA256).Hash
        $lzmaHash = (Get-FileHash (Join-Path $lzmaOutput $relative) -Algorithm SHA256).Hash
        $zlibHash = (Get-FileHash (Join-Path $zlibOutput $relative) -Algorithm SHA256).Hash
        if ($sourceHash -ne $lzmaHash -or $sourceHash -ne $zlibHash) {
            throw "Backend extraction mismatch: $relative"
        }
    }
    Write-Output "Real ZIP and 7z backend smoke test passed"
} finally {
    if (Test-Path -LiteralPath $smokeRoot) {
        Remove-Item -LiteralPath $smokeRoot -Recurse -Force
    }
}
