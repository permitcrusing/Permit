@echo off
setlocal DisableDelayedExpansion
cd /d "%~dp0"
if not exist "source\Permit.bundle" goto missing
where git.exe >nul 2>nul || goto missing
where gh.exe >nul 2>nul || goto missing
set "PERMIT_NODE="
if exist "%~dp0engine\node.exe" set "PERMIT_NODE=%~dp0engine\node.exe"
if not defined PERMIT_NODE for %%N in (node.exe) do set "PERMIT_NODE=%%~$PATH:N"
if not defined PERMIT_NODE if exist "%USERPROFILE%\.cache\codex-runtimes\codex-primary-runtime\dependencies\node\bin\node.exe" set "PERMIT_NODE=%USERPROFILE%\.cache\codex-runtimes\codex-primary-runtime\dependencies\node\bin\node.exe"
if not defined PERMIT_NODE goto missing
echo This publishes the packaged source to a private GitHub repository named Permit.
echo Local accounts, working files and binaries are excluded.
echo Branches: main and feature/permit-account-login
gh auth status --hostname github.com
if errorlevel 1 gh auth login --hostname github.com --web --git-protocol https --scopes workflow
if errorlevel 1 goto failed
echo Active GitHub account
gh api --hostname github.com user --jq .login
if errorlevel 1 goto failed
choice /C YN /M "Create or fill the empty private repository for this account"
if errorlevel 2 exit /b 0
if errorlevel 1 goto publish
exit /b 1
:publish
"%PERMIT_NODE%" "%~dp0tools\publish.mjs" --private
if errorlevel 1 goto failed
pause
exit /b 0
:missing
echo Requires the complete Permit! release, Git for Windows, GitHub CLI and Node.js 22+.
echo https://git-scm.com/download/win    https://cli.github.com/    https://nodejs.org/
:failed
echo Publication not confirmed. See README.md for help.
pause
exit /b 1
