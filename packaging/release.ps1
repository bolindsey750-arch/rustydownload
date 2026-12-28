# Builds the Windows installer on this PC and the macOS installers on a Mac over SSH,
# then uploads them to the GitHub release for the given tag.
#
# Usage: powershell -ExecutionPolicy Bypass -File packaging\release.ps1 v0.1.4
#   -MacHost <ssh host>   SSH host or alias for the Mac (default: macbook)
#   -Skip windows|macos   Build only one of the platforms
param(
    [Parameter(Mandatory = $true)][string]$Tag,
    [string]$MacHost = $(if ($env:RD_MAC_HOST) { $env:RD_MAC_HOST } else { 'macbook' }),
    [ValidateSet('', 'windows', 'macos')][string]$Skip = ''
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$version = $Tag.TrimStart('v')
$repo = 'bolindsey750-arch/rustydownload'
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null

function Check($what) { if ($LASTEXITCODE -ne 0) { throw "$what failed" } }

$cred = "protocol=https`nhost=github.com`n`n" | git credential fill
$token = (($cred | Where-Object { $_ -like 'password=*' }) -replace '^password=', '')
if (-not $token) { throw 'No GitHub credentials found' }
$headers = @{ Authorization = "Bearer $token"; Accept = 'application/vnd.github+json' }

function Upload($file) {
    $name = Split-Path $file -Leaf
    $release = $null
    for ($i = 0; $i -lt 60 -and -not $release; $i++) {
        try { $release = Invoke-RestMethod "https://api.github.com/repos/$repo/releases/tags/$Tag" -Headers $headers }
        catch { Start-Sleep 5 }
    }
    if (-not $release) { throw "Release $Tag was not found on GitHub" }
    $release.assets | Where-Object { $_.name -eq $name } | ForEach-Object {
        Invoke-RestMethod "https://api.github.com/repos/$repo/releases/assets/$($_.id)" -Method Delete -Headers $headers | Out-Null
    }
    Invoke-RestMethod "https://uploads.github.com/repos/$repo/releases/$($release.id)/assets?name=$name" -Method Post -Headers $headers -ContentType 'application/octet-stream' -InFile $file | Out-Null
    Write-Host "Uploaded $name"
}

$mac = $null
if ($Skip -ne 'macos') {
    $script = @"
set -euo pipefail
. ~/.cargo/env
export MACOSX_DEPLOYMENT_TARGET=11.0
mkdir -p ~/rust-remakes
cd ~/rust-remakes
[ -d rustydownload ] || git clone -q https://github.com/$repo.git
cd rustydownload
git fetch -q --tags --force origin
git checkout -q --detach $Tag
rm -rf dist && mkdir -p dist
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked -p rd-app --target `$t
  arch=x64
  if [ `$t = aarch64-apple-darwin ]; then arch=arm64; fi
  bash packaging/macos.sh target/`$t/release/rustydownload $version dist/rustydownload-macos-`$arch.dmg
done
"@
    $sh = Join-Path $env:TEMP 'rd-mac-build.sh'
    $log = Join-Path $env:TEMP 'rd-mac-build.log'
    [IO.File]::WriteAllText($sh, ($script -replace "`r", '') + "`n")
    Write-Host "Building macOS on $MacHost (log: $log)"
    $mac = Start-Process cmd.exe -ArgumentList "/c ssh -o BatchMode=yes -o ConnectTimeout=15 $MacHost bash -s < `"$sh`" > `"$log`" 2>&1" -NoNewWindow -PassThru
    $null = $mac.Handle
}

if ($Skip -ne 'windows') {
    if (git status --porcelain) { throw 'Commit or stash local changes before building a release' }
    $head = git rev-parse HEAD
    $tagged = git rev-parse "$Tag^{commit}"
    Check "Finding tag $Tag"
    if ($head -ne $tagged) { throw "Check out $Tag before building it" }
    Write-Host 'Building Windows'
    cargo build --release --locked -p rd-app
    Check 'Windows build'
    $iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 was not found' }
    & $iscc /Q "/DVersion=$version" packaging\windows.iss
    Check 'Windows installer'
    Upload (Join-Path $dist 'rustydownload-windows-x64-setup.exe')
}

if ($mac) {
    $mac.WaitForExit()
    if ($mac.ExitCode -ne 0) {
        Get-Content $log -Tail 30 | Write-Host
        throw "macOS build failed. Run the Release workflow on GitHub with platforms=macos-latest to build it there."
    }
    foreach ($arch in 'arm64', 'x64') {
        $name = "rustydownload-macos-$arch.dmg"
        $file = Join-Path $dist $name
        scp -q -o BatchMode=yes "${MacHost}:rust-remakes/rustydownload/dist/$name" $file
        Check "Copying $name"
        Upload $file
    }
}
