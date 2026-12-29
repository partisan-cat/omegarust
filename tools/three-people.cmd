@echo off
rem Three people on this computer, to try a project on a server together: a manager, a translator and a reviewer.
rem Each has an editor with settings, copies and a sign-in of its own. The translator is connected through a cable that
rem can be cut (crates\omegaq-cable): press Enter in its window.
rem The first build takes several minutes. If the server runs already, that one is used.
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
echo Building the server, the cable and the editor. The first time takes several minutes.
cargo build --release --locked -p omegaq-server -p omegaq-cable -p omegaq-editor || goto fail
echo.
netstat -ano | findstr /r /c:":7443 .*LISTENING" >nul
if errorlevel 1 (
  echo Starting the server in a window of its own.
  start "OmegaQ server" cmd /k cargo run --release --locked --quiet -p omegaq-server -- start --only-here
  timeout /t 4 /nobreak >nul
) else (
  echo The server runs already.
)
netstat -ano | findstr /r /c:":7444 .*LISTENING" >nul
if errorlevel 1 start "The translator's cable" cmd /k cargo run --release --locked --quiet -p omegaq-cable
call :person Manager localhost:7443
call :person Translator localhost:7444
call :person Reviewer localhost:7443
echo.
echo Three editors open, one after the other. In each: Project, Server, and connect to the address that it says here.
echo   Manager      localhost:7443
echo   Translator   localhost:7444   (through the cable)
echo   Reviewer     localhost:7443
echo The steps are in session 36 of the manual tests.
echo.
pause
exit /b 0

:person
set "OMEGAQ_SETTINGS=%APPDATA%\OmegaQ people\%~1\editor.json"
if not exist "%APPDATA%\OmegaQ people\%~1" mkdir "%APPDATA%\OmegaQ people\%~1"
if not exist "%OMEGAQ_SETTINGS%" > "%OMEGAQ_SETTINGS%" echo {"window_name": "%~1"}
start "%~1" cmd /c cargo run --release --locked --quiet -p omegaq-editor
timeout /t 3 /nobreak >nul
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
pause
exit /b 1
