@echo off
setlocal
cd /d "%~dp0..\apps\landing"
if errorlevel 1 goto :error

where npm >nul 2>&1
if errorlevel 1 (
  echo npm was not found. Install Node.js from https://nodejs.org/ and try again.
  pause
  exit /b 1
)

if not exist "node_modules" (
  echo Installing landing page dependencies...
  call npm install
  if errorlevel 1 goto :error
)

call npm run dev -- --open
if errorlevel 1 goto :error
exit /b 0

:error
echo.
echo The landing page could not be started.
pause
exit /b 1
