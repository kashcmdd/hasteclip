# Builds the Windows release into Releases/: the app with a pinned ffmpeg and
# OBS Studio's game capture hook next to it, packed by Velopack into an
# installer (NitroClip-win-Setup.exe), a portable zip, and the full + delta
# packages the installed app updates from.
#
# The release workflow runs this with the version semantic-release picked, and
# publishes Releases/* once every platform has built. It also runs locally:
#   pwsh scripts/release.ps1 -Version 0.0.1-local
# Needs Rust, and `vpk` (dotnet tool install -g vpk --version 1.2.161).
param(
    [Parameter(Mandatory)][string]$Version,
    [string]$WakeExe = '',
    [string]$SignParams = ''
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$root = Split-Path $PSScriptRoot
Set-Location $root
$repo = 'https://github.com/kashcmdd/hasteclip'

# The editor, thumbnails and probing run ffmpeg; shipping it means nothing else
# to install. Pinned, so an update only carries it when this changes.
$ffmpegVersion = '9.0.2'
$ffmpegSha256 = '60f467265b1e312373dbcd92200c2618a74850f98d3d078e94296bb3fa2047ba'

$work = Join-Path $root 'target\release-package'
$stage = Join-Path $work 'app'
$out = Join-Path $root 'Releases'
Remove-Item -Recurse -Force $stage, $out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage, $out | Out-Null

# The version goes into the .exe's details; the repo itself isn't changed
# (Cargo.lock follows the version, so it's put back too).
$cargo = Get-Content Cargo.toml -Raw
$lock = Get-Content Cargo.lock -Raw
($cargo -replace '(?m)^version = "[^"]*"', "version = `"$Version`"") | Set-Content Cargo.toml -NoNewline
try {
    # Build only the app crate with parallel codegen; dependencies are reused
    # from the CI cache built with the default profile, so a release compiles
    # just this crate instead of the whole tree. Keep the profile's thin-LTO
    # setting so the cached dependency artifacts stay link-compatible.
    cargo rustc --release -p hasteclip -- -C codegen-units=16
} finally {
    Set-Content Cargo.toml $cargo -NoNewline
    Set-Content Cargo.lock $lock -NoNewline
}
Copy-Item target\release\hasteclip.exe $stage
if ($WakeExe -and (Test-Path $WakeExe)) {
    Copy-Item $WakeExe (Join-Path $stage 'NitroWake.exe')
    Write-Host "Bundled NitroWake.exe in the installer/portable package"
} else {
    Write-Warning "No NitroWake.exe supplied; the installer will not include the wake phrase listener"
}

$zip = Join-Path $work "ffmpeg-$ffmpegVersion.zip"
if (-not (Test-Path $zip) -or (Get-FileHash $zip -Algorithm SHA256).Hash -ne $ffmpegSha256) {
    Invoke-WebRequest "https://github.com/GyanD/codexffmpeg/releases/download/$ffmpegVersion/ffmpeg-$ffmpegVersion-essentials_build.zip" -OutFile $zip
    $hash = (Get-FileHash $zip -Algorithm SHA256).Hash
    if ($hash -ne $ffmpegSha256) { throw "ffmpeg download has the wrong checksum: $hash" }
}
$unzipped = Join-Path $work 'ffmpeg'
$ffmpegDir = Join-Path $unzipped "ffmpeg-$ffmpegVersion-essentials_build"
if (-not (Test-Path "$ffmpegDir\bin\ffmpeg.exe")) {
    Remove-Item -Recurse -Force $unzipped -ErrorAction SilentlyContinue
    Expand-Archive $zip $unzipped
}
Copy-Item "$ffmpegDir\bin\ffmpeg.exe", "$ffmpegDir\bin\ffprobe.exe" $stage
Copy-Item "$ffmpegDir\LICENSE" (Join-Path $stage 'ffmpeg-LICENSE.txt')

# Game capture for games Windows' own capture can't see: OBS Studio's hook,
# its signed files unchanged (see fetch-game-hook.ps1).
$hookDest = Join-Path $work 'game-hook'
& (Join-Path $PSScriptRoot 'fetch-game-hook.ps1') -Dest $hookDest
Copy-Item -Recurse -Force $hookDest (Join-Path $stage 'game-hook')

# The previous release, so the update to this one can be a small delta. None
# the first time.
if ($env:GITHUB_TOKEN) {
    try {
        vpk download github --repoUrl $repo --token $env:GITHUB_TOKEN --outputDir $out
    } catch {
        Write-Warning "No previous release to make a delta from: $_"
    }
}

$packArgs = @(
    'pack',
    '--packId', 'NitroClip',
    '--packVersion', $Version,
    '--packDir', $stage,
    '--mainExe', 'hasteclip.exe',
    '--runtime', 'win-x64',
    '--packTitle', 'NitroClip',
    '--packAuthors', 'Nitro homelab (HasteClip by Kaillr)',
    '--icon', 'crates\app\assets\icon.ico',
    '--outputDir', $out
)
if ($SignParams) { $packArgs += @('--signParams', $SignParams) }
& vpk @packArgs
if ($LASTEXITCODE -ne 0) { throw "vpk pack failed with exit code $LASTEXITCODE" }
<# old pack command
vpk pack `
    --packId NitroClip `
    --packVersion $Version `
    --packDir $stage `
    --mainExe hasteclip.exe `
    --runtime win-x64 `
    --packTitle NitroClip `
    --packAuthors "Nitro homelab (HasteClip by Kaillr)" `
    --icon crates\app\assets\icon.ico `
    --outputDir $out
#>
