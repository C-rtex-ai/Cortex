@echo off
setlocal
cd /d "%~dp0.."

where git >nul 2>&1
if errorlevel 1 (
    echo [ERRO] O Git nao foi encontrado no PATH do sistema.
    echo Certifique-se de que o Git esta instalado e acessivel.
    goto :erro
)

echo ========================================================
echo       CORTEX - Commit e Sincronizacao com GitHub
echo ========================================================
echo.

rem O envio e sempre para origin/main. Se o commit saisse de outra branch, o push
rem enviaria a main local, que nao tem esse commit, e diria "Sucesso" sem enviar nada.
set "BRANCH="
for /f "delims=" %%B in ('git branch --show-current') do set "BRANCH=%%B"
if /i not "%BRANCH%"=="main" (
    echo [ERRO] Este clone esta na branch "%BRANCH%", e o envio usa a main.
    echo Rode "git switch main" e tente de novo. Nada foi commitado nem enviado.
    goto :erro
)

rem Pega a mensagem de commit via argumento, se informada
set "COMMIT_MSG=%*"

if "%COMMIT_MSG%"=="" (
    set /p "COMMIT_MSG=Digite a mensagem do commit (ENTER para mensagem padrao): "
)

if "%COMMIT_MSG%"=="" (
    set "COMMIT_MSG=Atualizacao Cortex (%date% %time%)"
)

rem O git add -A leva tudo o que aparece aqui, inclusive trabalho de outras sessoes.
rem Por isso a lista e mostrada e precisa de confirmacao.
set "PENDING="
for /f "delims=" %%S in ('git status --porcelain') do set "PENDING=1"
if defined PENDING (
    echo Alteracoes que serao commitadas:
    git status --short
    echo.
    choice /c SN /n /m "Adicionar e commitar tudo isso? [S/N] "
    if errorlevel 2 (
        echo Cancelado. Nada foi commitado nem enviado.
        goto :fim
    )
)

echo.
echo [1/4] Adicionando alteracoes (git add -A)...
git add -A
if errorlevel 1 goto :erro_commit

echo [2/4] Criando commit...
git diff --cached --quiet
if errorlevel 1 (
    git commit -m "%COMMIT_MSG%"
    if errorlevel 1 goto :erro_commit
) else (
    echo [INFO] Nenhuma alteracao pendente para commit.
)

echo [3/4] Puxando atualizacoes da main (git pull --rebase origin main)...
git pull --rebase origin main
if errorlevel 1 (
    echo.
    echo [ERRO] Falha ao sincronizar com origin/main. Verifique se ha conflitos pendentes com git status.
    goto :erro
)

echo [4/4] Enviando alteracoes para o GitHub (git push origin main)...
git push origin main
if errorlevel 1 (
    echo.
    echo [ERRO] Falha ao enviar para o GitHub. Verifique conexao ou permissoes.
    goto :erro
)

echo.
echo ========================================================
echo   Sucesso! Repositorio atualizado e enviado para a main!
echo ========================================================
goto :fim

:erro_commit
echo.
echo [ERRO] Nao foi possivel criar o commit. Um hook do git ou a identidade do git (user.name, user.email) pode estar bloqueando. Nada foi enviado.
goto :erro

:erro
echo.
echo O envio nao foi concluido. Veja a mensagem acima.
pause
exit /b 1

:fim
echo.
pause
exit /b 0
