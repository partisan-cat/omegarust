@echo off
rem Makes OmegaQ's editor for other computers: the portable version, and the installer if NSIS is here
rem (https://nsis.sourceforge.io). They go in the folder dist. The first time takes a good while.
rem Also the server, and a file .omegaq-update of the editor, which an administrator puts on a server so that everybody
rem gets this version. It is signed with your key. The first time this makes the key: keep a copy of it.
rem What is new, for people: write it in dist\new.txt before.
rem
rem For a customer, with their name, logo, colours and server (docs\CUSTOMERS.md): tools\pack.cmd NAME, which is a folder in
rem customers. Those files go in dist\NAME.
setlocal
cd /d "%~dp0.." || goto fail
where cargo >nul 2>nul || (echo Rust is not installed: https://rustup.rs & goto fail)
set "out=dist"
set "whose="
if not "%~1"=="" (
  if not exist "customers\%~1\customer.txt" (echo There is no customers\%~1\customer.txt & goto fail)
  set "out=dist\%~1"
  set whose=--customer "customers\%~1"
)
if not exist "%out%" mkdir "%out%"
cargo run --locked -p omegaq-pack -- key || goto fail
cargo run --locked -p omegaq-pack -- --out "%out%" %whose% || goto fail
if exist dist\new.txt (
  cargo run --locked -p omegaq-pack -- sign --out "%out%" --about dist\new.txt %whose% || goto fail
) else (
  cargo run --locked -p omegaq-pack -- sign --out "%out%" %whose% || goto fail
)
explorer "%out%"
exit /b 0

:fail
echo.
echo Stopped. Copy the text above into the chat.
pause
exit /b 1
