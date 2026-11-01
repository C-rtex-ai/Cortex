@echo off
rem Abre a landing page local no navegador (Vite, normalmente http://localhost:5173).
rem Instala as dependencias na primeira vez. Ctrl+C encerra o servidor.
rem Quem faz o trabalho e apps\landing\start.bat; este arquivo so o chama.

call "%~dp0..\apps\landing\start.bat"
exit /b %ERRORLEVEL%
