@echo off
rem The load simulation: 69 made-up people translate and review in three projects of one server at the same time, as fast as
rem quick people do, and at the end it is checked whether every text is there. The server is one of its own;
rem your own server and projects are not touched.
rem
rem   tools\load.cmd                          20 minutes, with test data that it makes itself
rem   tools\load.cmd --minutes 3              shorter
rem   tools\load.cmd --kill                   the server is ended hard in the middle, as in a power cut
rem   tools\load.cmd --data FOLDER            with the test data of the Java version (its folder build\load-data)
rem   tools\load.cmd --write-tms              every confirmed text also goes into the large TM
rem
rem It needs 4 GB of room on the disk. The computer should have nothing else to do, and must not go to sleep.
rem The report is report.md in the newest folder of those that open at the end. They are not in the project's folder, which
rem may be synchronised, but in OmegaQ-load among the data of programs.
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
set "OMEGAQ_LOAD=%LOCALAPPDATA%\OmegaQ-load"
echo Building the server and the simulation. The first time takes several minutes.
cargo build --release --locked -p omegaq-server -p omegaq-load || goto fail
echo.
cargo run --release --locked --quiet -p omegaq-load -- %*
if errorlevel 2 (echo. & echo SOMETHING IS LOST OR DIFFERENT: see the report. & goto fail)
if errorlevel 1 goto fail
echo.
echo Nothing is lost. The report is report.md in the newest folder. All of them can be deleted when you have read it.
explorer "%OMEGAQ_LOAD%"
pause
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
pause
exit /b 1
