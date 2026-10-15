@echo off
cd /d "%~dp0apps\docs"
if errorlevel 1 exit /b %errorlevel%
npm run dev