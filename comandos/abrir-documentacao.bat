@echo off
setlocal
rem Abre a documentacao local no navegador (Vite). As paginas sao geradas do README e de docs\*.md
rem a cada execucao (npm run dev = generate + vite). Ctrl+C encerra o servidor.
rem Se a landing ja estiver aberta, o Vite escolhe a proxima porta livre e abre a certa.

for %%I in ("%~dp0..") do set "ROOT=%%~fI"

where npm >nul 2>&1
if errorlevel 1 goto :no_npm

cd /d "%ROOT%\apps\docs"
if errorlevel 1 goto :fail

if not exist node_modules call npm install
if errorlevel 1 goto :fail

call npm run dev -- --open
if errorlevel 1 pause
exit /b %ERRORLEVEL%

:no_npm
echo npm nao foi encontrado. Instale o Node.js e tente de novo.

:fail
echo.
echo Nao foi possivel abrir a documentacao. Veja a mensagem acima.
pause
exit /b 1
