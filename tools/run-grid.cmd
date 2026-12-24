@echo off
rem Builds and opens the trial grid of module 0 (trials\grid). The first build takes several minutes.
setlocal
cd /d "%~dp0..\trials\grid" || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
echo Building the trial grid. The first time takes several minutes; later it opens at once.
cargo build --release --locked || goto fail
echo.
echo Opening the grid. This window can stay open; it closes with the grid.
cargo run --release --locked --quiet || goto fail
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
echo If it mentions fxc.exe, the Windows SDK is missing.
pause
exit /b 1
