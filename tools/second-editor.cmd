@echo off
rem Opens OmegaQ's editor beside the one that is open, as somebody else: with settings, copies and a sign-in of its own.
rem To try a server with two people on one computer.
setlocal
set "OMEGAQ_SETTINGS=%APPDATA%\OmegaQ second\editor.json"
call "%~dp0editor.cmd" %*
exit /b %errorlevel%
