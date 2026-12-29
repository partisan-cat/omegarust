@echo off
rem Writes the number of the next version in every file that has it: version.cmd 0.7.0
setlocal
cd /d "%~dp0.." || goto fail
if "%~1"=="" (echo Give the number: version.cmd 0.7.0 & goto fail)
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
cargo run --quiet --locked -p omegaq-pack -- number --version %1 || goto fail
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
pause
exit /b 1
