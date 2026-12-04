@echo off
setlocal
cd /d "%~dp0..\apps\landing"
if errorlevel 1 goto :erro

where npm >nul 2>&1
if errorlevel 1 (
  echo npm nao foi encontrado. Instale o Node.js em https://nodejs.org/ e tente de novo.
  pause
  exit /b 1
)

if not exist "node_modules" (
  echo Instalando as dependencias da landing...
  call npm install
  if errorlevel 1 goto :erro
)

call npm run dev -- --open
if errorlevel 1 goto :erro
exit /b 0

:erro
echo.
echo Nao foi possivel iniciar a landing. Veja a mensagem acima.
pause
exit /b 1
