@echo off
rem Makes the answer key again: what the Java version reads, finds and writes for the samples (README.md here).
rem It only reads the Java version in C:\OmegaQ, and has settings of its own: OmegaQ's are not touched.
setlocal
cd /d "%~dp0..\.."
set "JDK=C:\OmegaQ\JDK\jdk-25\bin"
set "APP=C:\OmegaQ\Source\build\install\OmegaQ_PM"
set "CLASSES=C:\OmegaRust\target\answer-key"
set "WORK=%TEMP%\omegaq-answer-key-%RANDOM%%RANDOM%"
set "SRC=tools\answer-key\src\org\omegat\workspace\jobs\AnswerKey.java"

if not exist "%JDK%\javac.exe" (echo Java 25 is not in %JDK% & goto fail)
if not exist "%APP%\OmegaT.jar" (echo The Java version is not built in %APP% & goto fail)
if not exist "samples\documents" (echo The samples are missing: docs\SAMPLES.md & goto fail)
if not exist "%CLASSES%" mkdir "%CLASSES%" || goto fail

"%JDK%\javac.exe" -encoding UTF-8 -nowarn -proc:none -cp "%APP%\OmegaT.jar;%APP%\lib\*" -d "%CLASSES%" "%SRC%" || goto fail
"%JDK%\java.exe" -Xmx3g -Djava.awt.headless=true --enable-native-access=ALL-UNNAMED -cp "%APP%\OmegaT.jar;%CLASSES%" org.omegat.workspace.jobs.AnswerKey samples tools\answer-key samples\answer-key "%WORK%" 2> "%CLASSES%\log.txt" || goto fail
echo.
echo The answer key is in samples\answer-key.
pause
exit /b 0

:fail
echo.
echo Stopped. The details are in %CLASSES%\log.txt
pause
exit /b 1
