@echo off
setlocal
rem Gera o instalador do Cortex (NSIS, instalacao por usuario). Passo a passo em docs\release.md.
rem Saida: target\release\bundle\nsis\Cortex_<versao>_x64-setup.exe
rem Demora: compila o host em release. Nao assina o instalador.

for %%I in ("%~dp0..") do set "ROOT=%%~fI"

where npm >nul 2>&1
if errorlevel 1 goto :no_npm

cd /d "%ROOT%\apps\desktop\ui"
if errorlevel 1 goto :fail

if not exist node_modules call npm ci
if errorlevel 1 goto :fail

echo Gerando o instalador: UI, build release do host e empacotamento NSIS...
call npm run installer
if errorlevel 1 goto :fail

rem O mais recente da pasta: um instalador de versao antiga pode ter ficado la.
set "INSTALLER="
for /f "delims=" %%F in ('dir /b /o-d "%ROOT%\target\release\bundle\nsis\*-setup.exe" 2^>nul') do if not defined INSTALLER set "INSTALLER=%%F"
if not defined INSTALLER goto :no_installer

echo.
echo Instalador: %ROOT%\target\release\bundle\nsis\%INSTALLER%
certutil -hashfile "%ROOT%\target\release\bundle\nsis\%INSTALLER%" SHA256
echo.
echo Publique o SHA-256 do arquivo exato que voce distribuir (docs\release.md).
pause
exit /b 0

:no_npm
echo npm nao foi encontrado. Instale o Node.js e tente de novo.
goto :fail

:no_installer
echo O build terminou, mas nenhum *-setup.exe apareceu em target\release\bundle\nsis.

:fail
echo.
echo Nao foi possivel gerar o instalador. Veja a mensagem acima.
pause
exit /b 1
