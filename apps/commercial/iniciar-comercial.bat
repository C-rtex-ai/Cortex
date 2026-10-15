@echo off
setlocal

cd /d "%~dp0"

if not exist node_modules (
    echo Instalando dependencias do Comercial...
    call npm install --loglevel=error || goto :fail
)

echo Iniciando o Comercial...
call npm run dev
exit /b %ERRORLEVEL%

:fail
echo Falha ao preparar ou iniciar o Comercial.
exit /b 1
