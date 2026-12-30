#Requires -Version 7.4
# Everything that Test-Update.ps1 needs, in one new folder that a test computer only reads: the
# setup, a setup of the version after it, the programs of the test, Node.js and this source.
# Builds in a copy of the commit, because the test signs with a key of its own that its engine knows.
param(
    [Parameter(Mandatory)][string] $Setup,
    # The folder of the packaged app for this kind of Windows, which the setup was made from. Without it, the test does
    # not try the version after this one.
    [string] $App,
    # A build folder that stays, for the compiled libraries of others.
    [string] $Keep,
    [Parameter(Mandatory)][string] $OutputDirectory
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../..'))
if (![IO.Path]::IsPathFullyQualified($OutputDirectory) -or (Test-Path -LiteralPath $OutputDirectory)) { throw 'Name a new folder with its full path.' }
$source = Join-Path $OutputDirectory 'source'
$built = "$OutputDirectory-cargo"
$null = New-Item -ItemType Directory $source, $built
$target = if ($Keep) { $Keep } else { $built }
if ($Keep) { & "$PSScriptRoot/Remove-OwnPrograms.ps1" $Keep }
git -C $repo archive --output "$built/source.tar" HEAD
& "$env:SystemRoot\System32\tar.exe" -xf "$built/source.tar" -C $source
Copy-Item -LiteralPath $Setup "$OutputDirectory/setup.exe"
Copy-Item -LiteralPath (Get-Command node).Source "$OutputDirectory/node.exe"
$test = "$source/clients/desktop/tests/next.mjs"
if ($App) { node $test make $App "$OutputDirectory/next.exe" }

$before = $env:CARGO_TARGET_DIR, $env:RUSTFLAGS
Push-Location "$source/clients/engine"
try {
    $env:CARGO_TARGET_DIR = $target
    # The test computer has no C++ runtime. The manifest is that of Build-Windows.ps1.
    $env:RUSTFLAGS = '-Ctarget-feature=+crt-static -Clink-arg=/MANIFEST:EMBED'
    # This one brings a key of its own and knows it without the file.
    cargo +1.90.0 test --locked --no-run --test update_installed
    node $test key "$OutputDirectory/next.key" "$source/server/crates/release/src/signature.rs"
    cargo +1.90.0 build --locked --bin muselens-engine
} finally {
    $env:CARGO_TARGET_DIR, $env:RUSTFLAGS = $before
    Pop-Location
}
$program = @(Get-ChildItem "$target/debug/deps/update_installed-*.exe")
if ($program.Count -ne 1) { throw 'The test of the updater was not built.' }
Copy-Item $program[0] "$OutputDirectory/update-installed.exe"
Copy-Item "$target/debug/muselens-engine.exe" "$OutputDirectory/engine.exe"
