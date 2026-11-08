@echo off
setlocal EnableDelayedExpansion
cd /d "%~dp0"

rem Finds the remote branch with the most recent commit and brings it to the local checkout.

git rev-parse --is-inside-work-tree >nul 2>&1 || (echo Not a git repository. & exit /b 1)

git status --porcelain > "%TEMP%\cortex-status.txt"
for %%F in ("%TEMP%\cortex-status.txt") do set SIZE=%%~zF
del "%TEMP%\cortex-status.txt" >nul 2>&1
if not "%SIZE%"=="0" (
  echo There are uncommitted changes. Commit or stash them first.
  exit /b 1
)

echo Fetching...
git fetch --prune origin || (echo Fetch failed. & exit /b 1)

set REMOTE=
for /f "delims=" %%B in ('git for-each-ref --sort^=-committerdate --format^="%%(refname:short)" refs/remotes/origin') do (
  if not defined REMOTE (
    if /i not "%%B"=="origin" if /i not "%%B"=="origin/HEAD" set REMOTE=%%B
  )
)
if not defined REMOTE (echo No remote branches found. & exit /b 1)

set LOCAL=!REMOTE:origin/=!
echo Most recent branch: !LOCAL!

git show-ref --verify --quiet refs/heads/!LOCAL!
if errorlevel 1 (
  git checkout -b "!LOCAL!" --track "!REMOTE!" || exit /b 1
) else (
  git checkout "!LOCAL!" || exit /b 1
  git pull --ff-only origin "!LOCAL!" || (echo Cannot fast-forward; local branch has diverged. & exit /b 1)
)

echo Done. On branch !LOCAL!.
endlocal
