@echo off
setlocal
rem Abre o Cortex desktop delegando pro Start.bat da raiz (build da UI,
rem build do host Tauri e execucao). Argumentos sao repassados:
rem   abrir-cortex.bat            (debug, com console)
rem   abrir-cortex.bat release    (release, sem janela de console)
call "%~dp0..\Start.bat" %*
exit /b %ERRORLEVEL%
