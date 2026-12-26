param(
    [ValidateSet('Debug', 'Release')]
    [string]$Configuration = 'Debug',
    [ValidateSet('win-x64', 'win-arm64')]
    [string]$Runtime = $(if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'win-arm64' } else { 'win-x64' }),
    [switch]$Background,
    [switch]$NoRun
)

$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    $output = Join-Path $PSScriptRoot "target/winui/$Runtime/$Configuration/app"
    dotnet build ui/HeadphoneControl.csproj -c $Configuration -r $Runtime -o "$output/"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    if (-not $NoRun) {
        $exe = Join-Path $output 'headphone-control.exe'
        if ($Background) {
            Start-Process -FilePath $exe -ArgumentList '--background'
        } else {
            Start-Process -FilePath $exe
        }
    }
} finally {
    Pop-Location
}
