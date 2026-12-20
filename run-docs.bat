@echo off
setlocal
rem Abre a documentacao local delegando pro atalho completo de comandos/
rem (confere npm, instala dependencia se faltar e abre o navegador).
call "%~dp0comandos\abrir-documentacao.bat" %*
exit /b %ERRORLEVEL%
