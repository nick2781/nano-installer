param(
    [string]$Project,
    [string]$Toolchain = "stable",
    [string]$Output,
    # Also write the installer package an estate deploys around the setup.
    [switch]$Msi,
    # Build only the CLI builder and visual GUI (used for parallel CI jobs).
    [switch]$OnlyTools,
    # Build only the three runtime stubs and run backend smoke tests.
    [switch]$OnlyStubs
)

if ($OnlyTools -and $OnlyStubs) {
    throw "-OnlyTools and -OnlyStubs cannot be combined"
}
if (($OnlyTools -or $OnlyStubs) -and $Project) {
    throw "-Project requires a full build without -OnlyTools or -OnlyStubs"
}
$buildTools = -not $OnlyStubs
$buildStubs = -not $OnlyTools

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$repoRoot = Split-Path -Parent $PSScriptRoot
$targetTriple = "x86_64-pc-windows-msvc"
$cargoRelease = Join-Path $repoRoot "target/$targetTriple/release"
$publishRelease = Join-Path $repoRoot "target/release"
$publishStubs = Join-Path $publishRelease "stubs"
if ($Output -and -not $Project) {
    throw "-Output requires -Project"
}

function Invoke-Checked {
    param([scriptblock]$Command, [string]$Description)

    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "$Description failed with exit code $LASTEXITCODE"
    }
}

Push-Location $repoRoot
try {
    # Read before the encoding audit below, so the CalVer check and the build
    # agree on which version is being released.
    $versionLine = Get-Content -LiteralPath (Join-Path $repoRoot "Cargo.toml") -Encoding UTF8 |
        Where-Object { $_ -match '^version\s*=\s*"' } |
        Select-Object -First 1
    if (-not $versionLine) {
        throw "Cargo.toml has no workspace version"
    }
    $workspaceVersion = [regex]::Match($versionLine, '"([^"]+)"').Groups[1].Value
    # A BOM-less script holding non-ASCII text is decoded with the ANSI code page
    # on Windows PowerShell, which silently corrupted the release-note footer once
    # already. Check it before anything expensive runs.
    & (Join-Path $PSScriptRoot "audit_script_encoding.ps1")

    # A release number is a date, so it can be wrong: the workspace version has
    # to follow CalVer, which keeps the tag, the changelog heading, and the
    # version resources in the built binaries telling the same story.
    & (Join-Path $PSScriptRoot "release_version.ps1") -Version $workspaceVersion

    # Keep a single uniform RUSTFLAGS across builder, GUI, and runtime stubs so
    # Cargo shares compiled gpui-kit and Win32 dependency artifacts instead of
    # rebuilding them per crate. Avoid /OPT:ICF=3 because aggressive COMDAT
    # folding breaks inventory/.CRT$XCU static initializers in gpui-kit.
    $previousRustFlags = $env:RUSTFLAGS
    try {
        $env:RUSTFLAGS = "-C target-feature=+crt-static"
        # Build the CLI builder and visual GUI separately from the three runtime
        # stubs so Cargo does not unify `nano-installer-core`'s `builder` feature
        # (and its `zip`/MSI dependencies) into the LZMA stub or uninstaller.
        if ($buildTools) {
            Invoke-Checked {
                & rustup run $Toolchain cargo build --locked --release `
                    --target $targetTriple `
                    -p nano-installer-native-cli `
                    -p nano-installer-gui
            } "Win10+ native builder and GUI build"
        }
        if ($buildStubs) {
            Invoke-Checked {
                & rustup run $Toolchain cargo build --locked --release `
                    --target $targetTriple `
                    -p nano-installer-stub-lzma `
                    -p nano-installer-stub-zlib `
                    -p nano-installer-uninstaller
            } "Win10+ native stubs build"
        }
    } finally {
        $env:RUSTFLAGS = $previousRustFlags
    }

    # Clean only previously staged outputs; never delete `target/release/` as a
    # whole because Cargo stores host proc-macro and build-script artifacts
    # under `target/release/{deps,build,.fingerprint}` for `--target` builds.
    if (Test-Path -LiteralPath $publishStubs) {
        Remove-Item -LiteralPath $publishStubs -Recurse -Force
    }
    if ($buildTools) {
        foreach ($name in @(
            "nano-installer-native-x64.exe",
            "nano-installer-gui-x64.exe"
        )) {
            $existing = Join-Path $publishRelease $name
            if (Test-Path -LiteralPath $existing) {
                Remove-Item -LiteralPath $existing -Force
            }
        }
    }
    New-Item -ItemType Directory -Force -Path $publishStubs | Out-Null
    if ($buildTools) {
        Copy-Item -LiteralPath (Join-Path $cargoRelease "nano-installer-native-x64.exe") `
            -Destination (Join-Path $publishRelease "nano-installer-native-x64.exe") -Force
        Copy-Item -LiteralPath (Join-Path $cargoRelease "nano-installer-gui-x64.exe") `
            -Destination (Join-Path $publishRelease "nano-installer-gui-x64.exe") -Force
    }
    if ($buildStubs) {
        foreach ($name in @(
            "lzma-stub-native.exe",
            "zlib-stub-native.exe",
            "uninst-stub-native.exe"
        )) {
            Copy-Item -LiteralPath (Join-Path $cargoRelease $name) `
                -Destination (Join-Path $publishStubs $name) -Force
        }
        & (Join-Path $PSScriptRoot "smoke_backends.ps1") -StubsDirectory $publishStubs
    }

    $builder = Join-Path $publishRelease "nano-installer-native-x64.exe"

    if ($Project) {
        $projectPath = if ([System.IO.Path]::IsPathRooted($Project)) {
            $Project
        } else {
            Join-Path $repoRoot $Project
        }
        $configPath = Join-Path $projectPath "installer_config.json"
        if (-not (Test-Path -LiteralPath $configPath)) {
            throw "Installer project not found: $projectPath"
        }
        # A project file is UTF-8 and may hold non-ASCII product names; without
        # the named encoding Windows PowerShell reads it with the ANSI code page.
        $config = Get-Content -LiteralPath $configPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $outputPath = if ($Output) {
            if ([System.IO.Path]::IsPathRooted($Output)) {
                $Output
            } else {
                Join-Path $repoRoot $Output
            }
        } else {
            Join-Path (Join-Path $projectPath "dist") $config.output.installer_name
        }
        $buildArguments = @("build", "--project", $projectPath, "--output", $outputPath)
        $packagePath = $null
        if ($Msi) {
            $packagePath = [System.IO.Path]::ChangeExtension($outputPath, ".msi")
            $buildArguments += @("--msi", $packagePath)
        }
        Invoke-Checked {
            & $builder @buildArguments
        } "Native setup build"
        & (Join-Path $PSScriptRoot "audit_embedded_uninstaller.ps1") `
            -Setup $outputPath `
            -ExpectedName $(if ($config.output.uninstaller_name) { $config.output.uninstaller_name } else { "uninst.exe" }) `
            -ExpectedVersion $(if ($config.project.file_version) { $config.project.file_version } else { $config.project.version })
        # The builder injects the manifest the project asked for, so the setup has
        # to declare the level and DPI behaviour this configuration resolves to.
        # Raw stubs carry no manifest on purpose; the builder adds it per project.
        & (Join-Path $PSScriptRoot "audit_application_manifest.ps1") `
            -File $outputPath `
            -ExpectLevel $(if ($config.install.require_admin) { "requireAdministrator" } else { "asInvoker" }) `
            -ExpectDpiAware $(if ($config.ui.dpi_aware -eq $false) { "false" } else { "true" })
        Write-Output "Native Win10+ setup: $outputPath"
        if ($packagePath) {
            Write-Output "Native Win10+ installer package: $packagePath"
        }
    }

    Write-Output "Native Win10+ toolchain: $publishRelease"
    Write-Output "Windows 10+ GUI: $(Join-Path $publishRelease 'nano-installer-gui-x64.exe')"
} finally {
    Pop-Location
}
