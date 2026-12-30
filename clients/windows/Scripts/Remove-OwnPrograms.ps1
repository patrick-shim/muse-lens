# Leaves only the libraries of others in a build folder that stays, so that cargo compiles every
# program of this repository again, whatever the times of its files say.
param([Parameter(Mandatory)][string] $Target)
$ErrorActionPreference = 'Stop'
if (!(Test-Path -LiteralPath $Target)) { return }
Get-ChildItem -LiteralPath $Target -Recurse -Force |
    Where-Object { $_.Name -match '^(lib)?(muselens|update_installed|native_pipe|old_journals)([-_.]|$)' } |
    Sort-Object { $_.FullName.Length } -Descending |
    ForEach-Object { if (Test-Path -LiteralPath $_.FullName) { Remove-Item -LiteralPath $_.FullName -Recurse -Force } }
