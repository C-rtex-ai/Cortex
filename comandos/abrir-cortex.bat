@echo off
setlocal
rem Inicia o Cortex desktop: build da UI, build do host Tauri e execucao.
rem Uso: abrir-cortex.bat            (debug, com console mostrando a saida)
rem      abrir-cortex.bat release    (release, sem janela de console)
rem Todos os caminhos saem da raiz do repositorio (a pasta acima de comandos).

for %%I in ("%~dp0..") do set "ROOT=%%~fI"

set "PROFILE=debug"
set "CARGO_FLAGS="
if /i "%~1"=="release" (
    set "PROFILE=release"
    set "CARGO_FLAGS=--release"
)

echo [1/3] UI (apps\desktop\ui)...
cd /d "%ROOT%\apps\desktop\ui"
if errorlevel 1 goto :fail
if not exist node_modules (
    call npm install
    if errorlevel 1 goto :fail
)
call npm run build
if errorlevel 1 goto :fail

echo [2/3] Host Tauri (cortex-desktop, %PROFILE%)...
cd /d "%ROOT%"
if errorlevel 1 goto :fail
cargo build -p cortex-desktop %CARGO_FLAGS%
if errorlevel 1 goto :fail

echo [3/3] Iniciando o Cortex...
rem Descomente para isolar os dados (o padrao e %LOCALAPPDATA%\Cortex):
rem set "CORTEX_DATA_DIR=%ROOT%\.cortex-data"
"%ROOT%\target\%PROFILE%\cortex-desktop.exe"
exit /b %ERRORLEVEL%

:fail
echo.
echo Falhou. Veja a mensagem acima.
pause
exit /b 1
