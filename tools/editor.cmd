@echo off
rem Builds and opens OmegaQ's editor (crates\omegaq-editor). The first build takes several minutes.
rem A project or documents dropped on this file are opened in it.
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
echo Building the editor. The first time takes several minutes; later it opens at once.
cargo build --release --locked -p omegaq-editor || goto fail
echo.
echo Opening the editor. This window can stay open; it closes with the editor.
cargo run --release --locked --quiet -p omegaq-editor -- %* || goto fail
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
echo If it mentions fxc.exe, the Windows SDK is missing.
pause
exit /b 1
