param(
    [string]$ZapretSource = "",
    [switch]$Run
)

$ErrorActionPreference = "Stop"
if ($ZapretSource) { $ZapretSource = (Resolve-Path -LiteralPath $ZapretSource).Path }
Set-Location $PSScriptRoot

$runtime = Join-Path $PSScriptRoot "dev-runtime"
$stage = Join-Path $PSScriptRoot "dist\stage"
$seed = -not (Test-Path -LiteralPath (Join-Path $runtime "general.bat") -PathType Leaf)
if ($seed) {
    if (-not $ZapretSource) { $ZapretSource = Join-Path $stage "zapret" }
    if (-not (Test-Path -LiteralPath (Join-Path $ZapretSource "general.bat") -PathType Leaf) -or
        (-not (Test-Path -LiteralPath (Join-Path $ZapretSource "bin\winws.exe") -PathType Leaf) -and
         -not (Test-Path -LiteralPath (Join-Path $ZapretSource "bin\winws2.exe") -PathType Leaf))) {
        throw "Run release.ps1 to prepare dist\stage, or pass -ZapretSource with an extracted official Flowseal archive."
    }
}

$toolBin = Join-Path $env:USERPROFILE ".rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$toolBin;$env:PATH"
Remove-Item Env:ZAPRET_NO_MANIFEST -ErrorAction SilentlyContinue
cargo build --locked
if ($LASTEXITCODE) { throw "Development build failed ($LASTEXITCODE)." }

if ($seed) {
    New-Item -ItemType Directory -Force $runtime | Out-Null
    foreach ($dir in "bin", "lists", "lua", "utils", ".service") {
        $source = Join-Path $ZapretSource $dir
        if (Test-Path -LiteralPath $source -PathType Container) {
            Copy-Item -LiteralPath $source -Destination $runtime -Recurse -Force
        }
    }
    Get-ChildItem -LiteralPath $ZapretSource -File -Filter "*.bat" |
        Where-Object Name -ne 'general.bat' |
        Copy-Item -Destination $runtime
    foreach ($component in "bin\sing-box.exe", "TgWsProxy_windows.exe") {
        $source = Join-Path $stage $component
        if (Test-Path -LiteralPath $source -PathType Leaf) {
            Copy-Item -LiteralPath $source -Destination (Join-Path $runtime $component)
        }
    }
    Copy-Item -LiteralPath (Join-Path $ZapretSource "general.bat") -Destination $runtime
}

$exe = Join-Path $runtime "ZapretGUI.exe"
Copy-Item -LiteralPath "target\debug\ZapretGUI.exe" -Destination $exe -Force
Write-Host "Development build: $exe"
if ($Run) { Start-Process -FilePath $exe -WorkingDirectory $runtime }
