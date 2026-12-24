# SprockyCAD installer for Windows.
#
#   irm https://raw.githubusercontent.com/2904nando/SprockyCAD/main/install.ps1 | iex
#
# To pick a channel, set $env:SPROCKY_CHANNEL first (stable, main, or preview/name).
$ErrorActionPreference = "Stop"

$repo = "2904nando/SprockyCAD"
$channel = if ($env:SPROCKY_CHANNEL) { $env:SPROCKY_CHANNEL } else { "main" }
$dir = if ($env:SPROCKY_INSTALL_DIR) { $env:SPROCKY_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Programs\sprocky" }
$target = "x86_64-pc-windows-msvc"

if ($channel -eq "stable") {
    $base = "https://github.com/$repo/releases/latest/download"
} else {
    $slug = $channel -replace "[^A-Za-z0-9]", "-"
    $base = "https://github.com/$repo/releases/download/channel-$slug"
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("sprocky-" + [Guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Write-Host "Downloading SprockyCAD ($channel, $target)..."
    $exe = Join-Path $tmp "sprocky.exe"
    try {
        Invoke-WebRequest "$base/sprocky-$target.exe" -OutFile $exe -UseBasicParsing
    } catch {
        throw "Channel '$channel' has no Windows build yet."
    }
    $sum = Join-Path $tmp "sum"
    Invoke-WebRequest "$base/sprocky-$target.exe.sha256" -OutFile $sum -UseBasicParsing

    $expected = ((Get-Content $sum -Raw) -split "\s+")[0].ToLower()
    $actual = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLower()
    if (-not $expected -or $expected -ne $actual) {
        throw "The download does not match its published checksum; nothing was installed."
    }

    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    Move-Item $exe (Join-Path $dir "sprocky.exe") -Force

    $config = Join-Path $env:APPDATA "sprocky"
    New-Item -ItemType Directory -Path $config -Force | Out-Null
    Set-Content -Path (Join-Path $config "channel") -Value $channel -Encoding ascii

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($userPath -split ";") -notcontains $dir) {
        [Environment]::SetEnvironmentVariable("Path", "$userPath;$dir", "User")
        Write-Host "Added $dir to your PATH. Open a new terminal to use 'sprocky'."
    }
    Write-Host "Installed to $dir\sprocky.exe"
    & (Join-Path $dir "sprocky.exe") version
} finally {
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
