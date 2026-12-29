@echo off
rem Builds and starts OmegaQ's server (crates\omegaq-server). The first build takes some minutes.
rem Without anything else only programs on this computer reach it. For other computers: server.cmd --address 0.0.0.0:7443
rem (Windows asks then whether the firewall may let it through).
rem An administrator who has lost the password gets a new one with: server.cmd admin NAME  (the server must not run)
rem A server with options of its own: server.cmd setup --data FOLDER --keep 30, then server.cmd --data FOLDER
rem Backups: server.cmd check-backup FOLDER, and server.cmd restore FOLDER --data NEW-FOLDER
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
echo Building the server. The first time takes some minutes.
cargo build --release --locked -p omegaq-server || goto fail
echo.
if "%~1"=="" (
  cargo run --release --locked --quiet -p omegaq-server -- start --only-here || goto fail
) else if "%~1"=="admin" (
  cargo run --release --locked --quiet -p omegaq-server -- %* || goto fail
) else if "%~1"=="check-backup" (
  cargo run --release --locked --quiet -p omegaq-server -- %* || goto fail
) else if "%~1"=="restore" (
  cargo run --release --locked --quiet -p omegaq-server -- %* || goto fail
) else if "%~1"=="setup" (
  cargo run --release --locked --quiet -p omegaq-server -- %* || goto fail
) else if "%~1"=="help" (
  cargo run --release --locked --quiet -p omegaq-server -- help || goto fail
) else (
  cargo run --release --locked --quiet -p omegaq-server -- start %* || goto fail
)
pause
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
pause
exit /b 1
