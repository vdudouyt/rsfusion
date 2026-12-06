<#
.SYNOPSIS
    Build one example for the Win32 port and run it on a Windows desktop.

.DESCRIPTION
    The port targets the GNU toolchain because the build script embeds the
    application manifest with `windres`. Install the `x86_64-pc-windows-gnu`
    target and a MinGW-w64 toolchain first.

    Without -Interactive the app opens, captures its client area to a PNG and
    exits after 600 ms. With -Interactive it runs its normal event loop, so it
    can be clicked and typed into by hand.

.EXAMPLE
    powershell -File scripts/windows-run.ps1 counter
    powershell -File scripts/windows-run.ps1 table_demo -Interactive
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Name,

    [string]$Out = (Join-Path $env:TEMP 'widgetlab-shots'),

    [switch]$Interactive
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $target = 'x86_64-pc-windows-gnu'
    cargo build --example $Name --target $target
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    $exe = Join-Path $root "target\$target\debug\examples\$Name.exe"
    if (-not (Test-Path $exe)) { throw "missing $exe" }

    if ($Interactive) {
        & $exe
    } else {
        New-Item -ItemType Directory -Force -Path $Out | Out-Null
        $png = Join-Path $Out "$Name.png"
        Remove-Item $png -Force -ErrorAction SilentlyContinue
        & $exe --widgetlab-snapshot $png
        if (-not (Test-Path $png)) { throw "$Name produced no snapshot" }
        Write-Output $png
    }
} finally {
    Pop-Location
}
