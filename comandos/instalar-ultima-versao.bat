@echo off
setlocal
rem Instala a versao mais recente do Cortex a partir do codigo no GitHub (origin/main).
rem O GitHub do Cortex nao publica instalador (sem Release, sem artefato de workflow), entao o setup e gerado aqui.
rem Passos: 1 atualiza este clone (fast-forward), 2 gera o instalador, 3 faz backup dos dados, 4 instala,
rem 5 pergunta se o backup deve ser excluido antes de terminar.
rem Backup: a pasta de dados do Cortex (CORTEX_DATA_DIR ou %LOCALAPPDATA%\Cortex) copiada para <pasta>-backup-<data>.
rem Na instalacao padrao essa pasta tambem guarda o cortex-desktop.exe, que entra no backup.
rem Exige git, Node.js e Rust, e que este clone esteja na branch main, sem nada que bloqueie o fast-forward.

if /i "%~1"=="--copia" goto :main

rem O git pode alterar este proprio arquivo ao atualizar, e o cmd le o .bat do disco linha a linha:
rem o trabalho roda de uma copia em %TEMP%.
for %%I in ("%~dp0..") do set "ROOT=%%~fI"
copy /y "%~f0" "%TEMP%\cortex-instalar-ultima-versao.bat" >nul
if errorlevel 1 goto :fail
call "%TEMP%\cortex-instalar-ultima-versao.bat" --copia "%ROOT%"
exit /b %ERRORLEVEL%

:main
set "ROOT=%~2"
set "BACKUP="

where git >nul 2>&1
if errorlevel 1 goto :no_git
where npm >nul 2>&1
if errorlevel 1 goto :no_npm
where cargo >nul 2>&1
if errorlevel 1 goto :no_cargo

call :ensure_closed

cd /d "%ROOT%"
if errorlevel 1 goto :fail

set "BRANCH="
for /f "delims=" %%B in ('git branch --show-current') do set "BRANCH=%%B"
if /i not "%BRANCH%"=="main" goto :wrong_branch

echo [1/5] Buscando a versao mais recente no GitHub, origin/main...
for /f "delims=" %%H in ('git rev-parse --short HEAD') do set "BEFORE=%%H"
git fetch origin main
if errorlevel 1 goto :fail
git merge --ff-only origin/main
if errorlevel 1 goto :git_blocked
for /f "delims=" %%H in ('git rev-parse --short HEAD') do set "AFTER=%%H"
if "%BEFORE%"=="%AFTER%" echo O clone ja estava em %AFTER%, a versao mais recente.
if not "%BEFORE%"=="%AFTER%" echo Atualizado: %BEFORE% -^> %AFTER%

echo.
echo [2/5] Gerando o instalador: UI, build release do host e empacotamento NSIS...
cd /d "%ROOT%\apps\desktop\ui"
if errorlevel 1 goto :fail
call npm ci
if errorlevel 1 goto :fail
call npm run installer
if errorlevel 1 goto :fail

rem O mais recente da pasta: um instalador de versao antiga pode ter ficado la.
set "INSTALLER="
for /f "delims=" %%F in ('dir /b /o-d "%ROOT%\target\release\bundle\nsis\*-setup.exe" 2^>nul') do if not defined INSTALLER set "INSTALLER=%%F"
if not defined INSTALLER goto :no_installer
set "SETUP=%ROOT%\target\release\bundle\nsis\%INSTALLER%"
echo Instalador: %SETUP%

echo.
echo [3/5] Backup dos dados do Cortex...
call :ensure_closed
set "DATA=%CORTEX_DATA_DIR%"
if not defined DATA set "DATA=%LOCALAPPDATA%\Cortex"
if "%DATA:~-1%"=="\" set "DATA=%DATA:~0,-1%"
if not exist "%DATA%" goto :no_data
set "STAMP="
for /f %%T in ('powershell -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"') do set "STAMP=%%T"
if not defined STAMP goto :no_stamp
set "BACKUP=%DATA%-backup-%STAMP%"
robocopy "%DATA%" "%BACKUP%" /E /R:1 /W:1 /NFL /NDL /NJH /NP
if errorlevel 8 goto :fail_backup
echo Backup criado em: %BACKUP%
goto :install

:no_data
echo Nao ha pasta de dados em %DATA%: primeira instalacao, sem backup.

:install
echo.
echo [4/5] Instalando. Conclua o assistente do instalador.
start "" /wait "%SETUP%"
if errorlevel 1 goto :fail_install
echo.
echo Cortex instalado.

echo.
echo [5/5] Backup
if not defined BACKUP goto :done
echo O backup dos seus dados esta em: %BACKUP%
choice /c SN /n /m "Excluir o backup agora? [S/N] "
if errorlevel 2 goto :keep_backup
rd /s /q "%BACKUP%"
if exist "%BACKUP%" goto :backup_not_deleted
echo Backup excluido.
goto :done

:keep_backup
echo Backup mantido. Para restaurar, feche o Cortex e rode:
echo   robocopy "%BACKUP%" "%DATA%" /E
goto :done

:backup_not_deleted
echo Nao foi possivel excluir todo o backup. Apague a pasta manualmente: %BACKUP%

:done
echo.
pause
exit /b 0

:ensure_closed
tasklist /FI "IMAGENAME eq cortex-desktop.exe" /NH 2>nul | find /I "cortex-desktop.exe" >nul
if errorlevel 1 exit /b 0
echo O Cortex esta aberto. Feche-o e pressione uma tecla para continuar.
pause >nul
goto :ensure_closed

:no_git
echo git nao foi encontrado. Instale o Git e tente de novo.
goto :fail

:no_npm
echo npm nao foi encontrado. Instale o Node.js e tente de novo.
goto :fail

:no_cargo
echo cargo nao foi encontrado. Instale o Rust e tente de novo.
goto :fail

:wrong_branch
echo Este clone esta na branch "%BRANCH%", e a atualizacao usa a main. Rode: git switch main
goto :fail

:git_blocked
echo Nao foi possivel avancar para origin/main sem perder alteracoes locais ou historico. Resolva no git e tente de novo.
goto :fail

:no_installer
echo O build terminou, mas nenhum *-setup.exe apareceu em target\release\bundle\nsis.
goto :fail

:no_stamp
echo Nao foi possivel obter a data para nomear o backup. Nada foi instalado.
goto :fail

:fail_backup
echo O backup falhou. Nada foi instalado. Backup incompleto: %BACKUP%
goto :fail

:fail_install
echo A instalacao nao foi concluida.
if defined BACKUP echo Seu backup foi mantido em: %BACKUP%

:fail
echo.
echo Nao foi possivel instalar a versao mais recente. Veja a mensagem acima.
pause
exit /b 1
