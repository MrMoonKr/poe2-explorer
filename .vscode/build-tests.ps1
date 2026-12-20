# Builds a binary's unit tests (the explorer's by default) and copies the test executable to a fixed path, so launch.json can debug it.
# cargo names the executable with a hash (target/debug/deps/ggpk_explorer-<hash>.exe); the copy keeps its PDB link.
param([string]$Bin = 'ggpk-explorer')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$exe = cargo test --bin $Bin --no-run --message-format=json-render-diagnostics |
    ForEach-Object { try { $_ | ConvertFrom-Json } catch { $null } } |
    Where-Object { $_ -and $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable } |
    Select-Object -Last 1 -ExpandProperty executable
if ($LASTEXITCODE -ne 0 -or -not $exe) { throw 'the tests did not build' }
Copy-Item $exe "target/debug/$Bin-tests.exe" -Force
Write-Host "tests: $exe -> target/debug/$Bin-tests.exe"
