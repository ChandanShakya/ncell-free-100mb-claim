# Install ncell-free-100mb-claim on Windows.
# Usage:
#   .\install.ps1                 # rust-gui (also go-gui, python-gui, *-tui), local binary or latest GitHub release
#   (no Blood build for Windows - Blood Windows support is experimental)
#   .\install.ps1 -App rust-tui
# Uninstall: Remove-Item "$env:LOCALAPPDATA\ncell-claim\ncell-claim-*.exe"
param(
    [string]$App = "rust-gui",
    [string]$Repo = "ChandanShakya/ncell-free-100mb-claim"
)
$ErrorActionPreference = "Stop"
$Name = "ncell-claim-$App-windows-amd64.exe"
$Dest = Join-Path $env:LOCALAPPDATA "ncell-claim"
New-Item -ItemType Directory -Force -Path $Dest | Out-Null
$Target = Join-Path $Dest $Name

$local = @(".\$Name", ".\dist\$Name", (Join-Path $PSScriptRoot $Name)) |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if ($local) {
    Copy-Item $local $Target -Force
} else {
    Write-Host "Downloading $Name from github.com/$Repo releases..."
    Invoke-WebRequest "https://github.com/$Repo/releases/latest/download/$Name" -OutFile $Target
    try {
        $sums = (Invoke-WebRequest "https://github.com/$Repo/releases/latest/download/SHA256SUMS").Content
        $line = ($sums -split "`n") | Where-Object { $_ -match [regex]::Escape($Name) } | Select-Object -First 1
        if ($line) {
            $expected = ($line -split '\s+')[0].ToLower()
            $actual = (Get-FileHash $Target -Algorithm SHA256).Hash.ToLower()
            if ($expected -ne $actual) {
                Remove-Item $Target
                throw "Checksum verification failed; not installing."
            }
            Write-Host "Checksum OK."
        }
    } catch {
        Write-Warning "Checksum verification skipped/failed: $_"
    }
}
Write-Host "Installed $Target"
Write-Host "Double-click it, or run: $Target"
Write-Host "Note: unsigned binary, SmartScreen may warn (More info -> Run anyway)."
Write-Host "Uninstall: Remove-Item $Target"
