@echo off
rem Makes OmegaQ's editor for other computers: the portable version, and the installer if NSIS is here
rem (https://nsis.sourceforge.io). They go in the folder dist. The first time takes a good while.
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
cargo run --locked -p omegaq-pack -- --out dist || goto fail
explorer dist
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
pause
exit /b 1
