@echo off
setlocal
cd /d "%~dp0" || exit /b 1
title PrivacyGate
set "PRIVACYGATE_DESKTOP=1"
if not exist "frontend\dist\index.html" goto missing
set "APP=target\privacygate.exe"
if exist "target\debug\privacygate.exe" set "APP=target\debug\privacygate.exe"
if exist "target\release\privacygate.exe" set "APP=target\release\privacygate.exe"
if not exist "%APP%" goto missing
echo PrivacyGate - the local address will appear below.
echo Keep this window open. Press Ctrl+C to stop the server.
echo Opening a signed-in tab in your default browser...
"%APP%"
if errorlevel 1 pause
exit /b
:missing
echo Please build the app first. See README.md
pause
exit /b 1
