# Local release: test, build, package and publish a GitHub release (no CI minutes used).
# Usage: pwsh scripts/release.ps1 -Version 0.1.0 [-NotesFile docs/release-notes.md] [-Draft]
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$NotesFile = "",
    [switch]$Draft
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$tag = "v$Version"

$cargoVersion = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
if ($cargoVersion -ne $Version) { throw "Cargo.toml version is $cargoVersion, expected $Version" }
if (git status --porcelain) { throw "Working tree is not clean" }

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p galileo

$name = "galileo-$tag-windows-x64"
$dist = Join-Path $root "dist"
Remove-Item -Recurse -Force (Join-Path $dist $name) -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force (Join-Path $dist $name) | Out-Null
Copy-Item target/release/galileo.exe, README.md, LICENSE, CHANGELOG.md (Join-Path $dist $name)
Copy-Item samples (Join-Path $dist "$name/samples") -Recurse
$zip = Join-Path $dist "$name.zip"
Compress-Archive -Path (Join-Path $dist "$name/*") -DestinationPath $zip -Force
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Set-Content (Join-Path $dist "$name.zip.sha256")

if (-not (git tag --list $tag)) { git tag -a $tag -m "Galileo $tag" }
git push origin $tag

$ghArgs = @("release", "create", $tag, $zip, (Join-Path $dist "$name.zip.sha256"), "--title", "Galileo $tag")
if ($NotesFile) { $ghArgs += @("--notes-file", $NotesFile) } else { $ghArgs += "--generate-notes" }
if ($Draft) { $ghArgs += "--draft" }
gh @ghArgs
Write-Host "Released $tag ($zip, sha256 $hash)"
