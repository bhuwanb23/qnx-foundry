@echo off
rem Run cargo with CARGO_HOME inside this folder (keeps C: free).
rem Usage: cargo-local.cmd build -p foundry-core
setlocal
set "CARGO_HOME=%~dp0.cargo-home"
if not exist "%CARGO_HOME%" mkdir "%CARGO_HOME%"
cargo %*
exit /b %ERRORLEVEL%
