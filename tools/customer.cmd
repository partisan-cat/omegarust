@echo off
rem Starts the editor as a customer has it (docs\CUSTOMERS.md), without making packages: tools\customer.cmd NAME, which is
rem a folder in customers. Without a name it is the example.
rem Its settings are in a folder of their own (%APPDATA%, then the id of the customer): your own editor stays as it is.
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
set "name=%~1"
if "%name%"=="" set "name=example"
if not exist "customers\%name%\customer.txt" (echo There is no customers\%name%\customer.txt & goto fail)
set "OMEGAQ_CUSTOMER=%cd%\customers\%name%"
cargo run --locked --release -p omegaq-editor || goto fail
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
pause
exit /b 1
