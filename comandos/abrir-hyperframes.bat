@echo off
setlocal
rem Abre o estudio do HyperFrames para o video do anuncio. O estudio fica em http://localhost:3002
rem (porta padrao do "hyperframes preview"). Ctrl+C encerra.
rem
rem O projeto vive em apps\commercial\hyperframes\anuncio, a pasta de novos trabalhos do anuncio
rem (a skill cortex-commercial manda criar pasta nova, sem mexer nas composicoes do Remotion).
rem Na primeira vez ele e criado com "npx hyperframes init anuncio"; depois so abre o preview.
rem O HyperFrames nao e dependencia do repositorio: o npx baixa o pacote "hyperframes" quando precisa.

for %%I in ("%~dp0..") do set "ROOT=%%~fI"
set "PROJECTS=%ROOT%\apps\commercial\hyperframes"
set "PROJECT=anuncio"

where npx >nul 2>&1
if errorlevel 1 goto :no_npx

if exist "%PROJECTS%\%PROJECT%" goto :preview

echo Criando o projeto HyperFrames "%PROJECT%" em %PROJECTS%
if not exist "%PROJECTS%" mkdir "%PROJECTS%"
cd /d "%PROJECTS%"
if errorlevel 1 goto :fail
call npx hyperframes init %PROJECT%
if errorlevel 1 goto :fail

:preview
cd /d "%PROJECTS%\%PROJECT%"
if errorlevel 1 goto :fail
echo Abrindo o estudio do HyperFrames: http://localhost:3002
call npx hyperframes preview
if errorlevel 1 pause
exit /b %ERRORLEVEL%

:no_npx
echo npx nao foi encontrado. Instale o Node.js e tente de novo.

:fail
echo.
echo Nao foi possivel abrir o HyperFrames. Veja a mensagem acima.
pause
exit /b 1
