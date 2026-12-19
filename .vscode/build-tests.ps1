# Builds the explorer's unit tests and copies the test executable to a fixed path, so launch.json can debug it.
# cargo names the executable with a hash (target/debug/deps/ggpk_explorer-<hash>.exe); the copy keeps its PDB link.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$exe = cargo test --bin ggpk-explorer --no-run --message-format=json-render-diagnostics |
    ForEach-Object { try { $_ | ConvertFrom-Json } catch { $null } } |
    Where-Object { $_ -and $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable } |
    Select-Object -Last 1 -ExpandProperty executable
if ($LASTEXITCODE -ne 0 -or -not $exe) { throw 'the tests did not build' }
Copy-Item $exe 'target/debug/ggpk-explorer-tests.exe' -Force
Write-Host "tests: $exe -> target/debug/ggpk-explorer-tests.exe"
