@echo off
rem Runs every check of the project on this computer and keeps what they say in samples\audit\results.txt,
rem for the audit. Double-click it. Nothing in the project is changed: it only builds, tests and reads.
rem The first time takes a good while. If another build is running, each waits for the other.
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
set "CARGO_TERM_COLOR=never"
if not exist samples\audit mkdir samples\audit || goto fail
if not exist samples\audit\tried mkdir samples\audit\tried || goto fail
set "OUT=samples\audit\results.txt"
set "FAILED=0"

> "%OUT%" echo OmegaQ in Rust: checks on Windows, begun %DATE% %TIME%
>> "%OUT%" ver
>> "%OUT%" cargo --version 2>&1
>> "%OUT%" rustc --version 2>&1

set "STEP=1 of 6: formatting, cargo fmt --all --check"
call :begin
cargo fmt --all --check >> "%OUT%" 2>&1
set "CODE=%errorlevel%"
call :end

set "STEP=2 of 6: all tests, cargo test --workspace"
call :begin
cargo test --workspace --locked >> "%OUT%" 2>&1
set "CODE=%errorlevel%"
call :end

set "STEP=3 of 6: clippy, cargo clippy --workspace --all-targets -- -D warnings"
call :begin
cargo clippy --workspace --all-targets --locked -- -D warnings >> "%OUT%" 2>&1
set "CODE=%errorlevel%"
call :end

set "STEP=4 of 6: tests built for release, with the whole comparison with Java: core, CLI, net"
call :begin
cargo test --release --locked -p omegaq-core -p omegaq-cli -p omegaq-net >> "%OUT%" 2>&1
set "CODE=%errorlevel%"
call :end

set "STEP=5 of 6: the editor builds for release"
call :begin
cargo build --release --locked -p omegaq-editor >> "%OUT%" 2>&1
set "CODE=%errorlevel%"
call :end

set "STEP=6 of 6: every sample document in and out again, omegaq try"
call :begin
cargo build --release --locked --quiet -p omegaq-cli >> "%OUT%" 2>&1
set "CODE=%errorlevel%"
if not "%CODE%"=="0" goto tried
for %%F in ("samples\documents\*") do (
    >> "%OUT%" echo.
    >> "%OUT%" echo --- %%~nxF
    cargo run --release --locked --quiet -p omegaq-cli -- try --out samples\audit\tried "%%~F" >> "%OUT%" 2>&1 || set "CODE=1"
)
:tried
call :end

>> "%OUT%" echo.
>> "%OUT%" echo ALL DONE %DATE% %TIME%, steps that failed: %FAILED%
echo.
echo All done. Steps that failed: %FAILED%
echo What they said is in %OUT%
echo Now tell Claude in the chat that it has finished.
pause
exit /b 0

:begin
echo.
echo --- %STEP% ... %TIME%
>> "%OUT%" echo.
>> "%OUT%" echo ==================================================================
>> "%OUT%" echo STEP %STEP%
>> "%OUT%" echo begun %TIME%
exit /b 0

:end
if not "%CODE%"=="0" goto bad
echo     passed
>> "%OUT%" echo RESULT %STEP%: passed, ended %TIME%
exit /b 0

:bad
echo     FAILED
set /a FAILED+=1
>> "%OUT%" echo RESULT %STEP%: FAILED with code %CODE%, ended %TIME%
exit /b 0

:fail
echo.
echo Stopped before the checks began. Copy the text above into the chat.
pause
exit /b 1
