@echo off
setlocal
rem Inicia o Cortex desktop: build da UI, build do host Tauri e execução.
rem Uso: iniciar-cortex.bat            (debug, com console mostrando a saída)
rem      iniciar-cortex.bat release    (release, sem janela de console)

cd /d "%~dp0"

set PROFILE=debug
set CARGO_FLAGS=
if /i "%~1"=="release" (
    set PROFILE=release
    set CARGO_FLAGS=--release
)

echo [1/3] UI (apps\desktop\ui)...
pushd apps\desktop\ui
if not exist node_modules (
    call npm install || goto :fail
)
call npm run build || goto :fail
popd

echo [2/3] Host Tauri (cortex-desktop, %PROFILE%)...
cargo build -p cortex-desktop %CARGO_FLAGS% || goto :fail

echo [3/3] Iniciando o Cortex...
rem Descomente para isolar os dados (o padrao e %LOCALAPPDATA%\Cortex):
rem set CORTEX_DATA_DIR=%~dp0.cortex-data
"target\%PROFILE%\cortex-desktop.exe"
exit /b %ERRORLEVEL%

:fail
echo Falhou. Veja a mensagem acima.
popd 2>nul
exit /b 1