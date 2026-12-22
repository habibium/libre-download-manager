<#
.SYNOPSIS
    Builds, tests and publishes the Windows app.
.DESCRIPTION
    Needs the .NET SDK named in global.json and, for the native compiler, the C++ build tools of
    Visual Studio with the libraries for the architecture. The output folder then holds everything
    the app needs besides the engine: put ldmd.exe, ldm.exe, ldm-native-host.exe and the extension
    folder next to it.
.PARAMETER Programs
    Folder with ldmd.exe and ldm-testserver.exe for the integration tests.
.EXAMPLE
    ./build.ps1 -Architecture arm64 -SkipTests
#>
[CmdletBinding()]
param(
    [ValidateSet('x64', 'arm64')]
    [string] $Architecture = 'x64',
    [string] $Output = (Join-Path $PSScriptRoot "artifacts/$Architecture"),
    [string] $Programs = (Join-Path $PSScriptRoot '../../target/debug'),
    [switch] $SkipTests
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-Dotnet {
    & dotnet @args
    if ($LASTEXITCODE -ne 0) {
        throw "dotnet $($args[0]) failed with exit code $LASTEXITCODE"
    }
}

# global.json only counts from its own folder on.
Push-Location $PSScriptRoot
try {
    if (-not $SkipTests) {
        $env:LDM_BIN = (Resolve-Path $Programs).Path
        Invoke-Dotnet test --project tests/LibreDownloadManager.Core.Tests
    }

    if (Test-Path $Output) {
        Remove-Item $Output -Recurse -Force
    }
    Invoke-Dotnet publish src/LibreDownloadManager -c Release -r "win-$Architecture" -o $Output

    # Kept for crash reports, but nothing the user needs.
    $symbols = "$($Output.TrimEnd('/', '\'))-symbols"
    New-Item $symbols -ItemType Directory -Force | Out-Null
    Get-ChildItem $Output -Filter *.pdb | Move-Item -Destination $symbols -Force

    # Without the resource index and what it points to, the app stops before it shows a window.
    foreach ($file in 'LibreDownloadManager.exe', '*.pri', 'Microsoft.ui.xaml.dll', 'Assets/AppIcon.ico') {
        if (-not (Test-Path (Join-Path $Output $file))) {
            throw "$file is missing in the published app"
        }
    }
    $size = (Get-ChildItem $Output -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
    Write-Host ('Published to {0} ({1:N1} MB)' -f $Output, $size)
}
finally {
    Pop-Location
}
