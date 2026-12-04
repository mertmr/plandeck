# Builds the Microsoft Store package (.msix) from the release PlanDeck.exe. Runs on Windows with the
# Windows SDK (GitHub's windows-latest machines have it). The package is left unsigned: the Store signs it.
#
# Usage: pwsh packaging/windows/make-msix.ps1 -Exe <PlanDeck.exe> -Version <0.2.0> -Out <file.msix>
param(
  [Parameter(Mandatory)] [string] $Exe,
  [Parameter(Mandatory)] [string] $Version,
  [Parameter(Mandatory)] [string] $Out
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$here = $PSScriptRoot
$root = Resolve-Path "$here/../.."

# Newest Windows SDK tools.
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Directory |
  Where-Object { $_.Name -match '^10\.' -and (Test-Path "$($_.FullName)\x64\makeappx.exe") } |
  Sort-Object { [version]$_.Name } | Select-Object -Last 1
if (-not $sdk) { throw 'Windows SDK not found (makeappx.exe)' }
$makeappx = "$($sdk.FullName)\x64\makeappx.exe"
$makepri = "$($sdk.FullName)\x64\makepri.exe"

$store = Get-Content "$here/store.json" -Raw | ConvertFrom-Json
if ($store.identityName -like '*Placeholder*') {
  Write-Warning 'store.json still has placeholder names: this package can be installed for testing but not uploaded to the Store.'
}

$layout = Join-Path ([IO.Path]::GetTempPath()) "plandeck-msix-$PID"
Remove-Item $layout -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$layout/Assets" | Out-Null

Copy-Item $Exe "$layout/PlanDeck.exe"
Copy-Item "$root/CREDITS.md", "$root/assets/fonts/OFL.txt" $layout
Copy-Item "$here/Assets/*.png" "$layout/Assets"
(Get-Content "$here/AppxManifest.xml" -Raw).
  Replace('__IDENTITY_NAME__', $store.identityName).
  Replace('__DISPLAY_NAME__', $store.displayName).
  Replace('__PUBLISHER_DISPLAY_NAME__', $store.publisherDisplayName).
  Replace('__PUBLISHER__', $store.publisher).
  Replace('__VERSION__', $Version) |
  Set-Content "$layout/AppxManifest.xml" -Encoding utf8NoBOM

# resources.pri tells Windows which logo file to use for each screen scale and size.
$pricfg = Join-Path ([IO.Path]::GetTempPath()) "plandeck-priconfig-$PID.xml"
& $makepri createconfig /cf $pricfg /dq en-US /pv 10.0.0 /o | Out-Null
if ($LASTEXITCODE) { throw "makepri createconfig failed" }
# Keep every scale in the one resources.pri; split files are only read from app bundles.
$cfg = [xml](Get-Content $pricfg -Raw)
$cfg.SelectNodes('//packaging') | ForEach-Object { [void]$_.ParentNode.RemoveChild($_) }
$cfg.Save($pricfg)
& $makepri new /pr $layout /cf $pricfg /mn "$layout/AppxManifest.xml" /of "$layout/resources.pri" /o
if ($LASTEXITCODE) { throw "makepri new failed" }
Remove-Item $pricfg
if (Get-ChildItem "$layout/resources.*.pri") { throw 'makepri split the resources into several files' }

New-Item -ItemType Directory -Force (Split-Path -Parent $Out) | Out-Null
& $makeappx pack /d $layout /p $Out /o
if ($LASTEXITCODE) { throw "makeappx pack failed" }
Remove-Item $layout -Recurse -Force
Write-Host "Wrote $Out"
