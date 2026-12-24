@echo off
rem First setup on Guido's computer: checks the tools, keeps build output and Git's data out of the synced
rem folder, tests the project, and sends it to GitHub. Safe to run again.
setlocal
cd /d "%~dp0.."
set "REPO=https://github.com/partisan-cat/omegarust.git"

where git >nul 2>nul || (echo Git is not installed: https://git-scm.com/download/win & goto fail)
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)

if not exist "C:\OmegaRust" mkdir "C:\OmegaRust" || goto fail
if not exist .cargo mkdir .cargo
> .cargo\config.toml echo [build]
>> .cargo\config.toml echo target-dir = "C:/OmegaRust/target"

echo.
echo --- Testing the project (the first time takes a few minutes)
cargo test --workspace --locked || goto fail

if not exist .git (
  git init -b main --separate-git-dir "C:\OmegaRust\git" . || goto fail
)
git remote get-url origin >nul 2>nul || git remote add origin "%REPO%" || goto fail
git add -A || goto fail
git diff --cached --quiet || git commit -m "OmegaQ in Rust: project set up" || goto fail

echo.
echo --- Sending to GitHub
git push -u origin main || (echo The repository must exist first, empty: https://github.com/new & goto fail)
echo.
echo Done. The checks run at https://github.com/partisan-cat/omegarust/actions
pause
exit /b 0

:fail
echo.
echo Stopped. Nothing was lost: copy the text above into the chat.
pause
exit /b 1
