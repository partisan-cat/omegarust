@echo off
rem Module 1: takes PO and XLIFF files in and out again and says whether they come back the same.
rem Drop files on this one, or double-click it to try the two samples.
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
echo Building. The first time takes a few minutes; later it is at once.
cargo build --release --locked --quiet -p omegaq-cli || goto fail
if not "%~1"=="" goto files

if not exist samples\tried mkdir samples\tried
for %%F in ("samples\documents\05-firefox-ios-es-AR.xliff" "samples\documents\06-godot-editor-es_AR.po") do (
    echo.
    cargo run --release --locked --quiet -p omegaq-cli -- try --out samples\tried "%%~F"
)
echo.
echo The marked copies are in samples\tried.
pause
exit /b 0

:files
echo.
cargo run --release --locked --quiet -p omegaq-cli -- try "%~f1"
shift
if not "%~1"=="" goto files
echo.
pause
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
pause
exit /b 1
