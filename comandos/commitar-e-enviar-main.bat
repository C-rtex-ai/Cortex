@echo off
setlocal
cd /d "%~dp0.."

where git >nul 2>&1
if errorlevel 1 (
    echo [ERRO] O Git nao foi encontrado no PATH do sistema.
    echo Certifique-se de que o Git esta instalado e acessivel.
    goto :fim
)

echo ========================================================
echo       CORTEX - Commit e Sincronizacao com GitHub
echo ========================================================
echo.

rem Pega a mensagem de commit via argumento, se informada
set "COMMIT_MSG=%*"

if "%COMMIT_MSG%"=="" (
    set /p "COMMIT_MSG=Digite a mensagem do commit (ENTER para mensagem padrao): "
)

if "%COMMIT_MSG%"=="" (
    set "COMMIT_MSG=Atualizacao Cortex (%date% %time%)"
)

echo.
echo [1/4] Adicionando alteracoes (git add -A)...
git add -A

echo [2/4] Criando commit...
git diff --cached --quiet
if errorlevel 1 (
    git commit -m "%COMMIT_MSG%"
) else (
    echo [INFO] Nenhuma alteracao pendente para commit.
)

echo [3/4] Puxando atualizacoes da main (git pull --rebase origin main)...
git pull --rebase origin main
if errorlevel 1 (
    echo.
    echo [ERRO] Falha ao sincronizar com origin/main. Verifique se ha conflitos pendentes.
    goto :fim
)

echo [4/4] Enviando alteracoes para o GitHub (git push origin main)...
git push origin main
if errorlevel 1 (
    echo.
    echo [ERRO] Falha ao enviar para o GitHub. Verifique conexao ou permissoes.
    goto :fim
)

echo.
echo ========================================================
echo   Sucesso! Repositorio atualizado e enviado para a main!
echo ========================================================

:fim
echo.
pause
exit /b 0
