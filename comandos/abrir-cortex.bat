@echo off
rem Abre o Cortex local: build da UI, build do host Tauri e execucao.
rem Uso: abrir-cortex.bat            (debug, com console mostrando a saida)
rem      abrir-cortex.bat release    (release, sem janela de console)
rem Quem faz o trabalho e o Start.bat da raiz; este arquivo so o chama.

call "%~dp0..\Start.bat" %*
if errorlevel 1 pause
exit /b %ERRORLEVEL%
