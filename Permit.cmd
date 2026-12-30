@echo off
chcp 65001 >nul
setlocal DisableDelayedExpansion
cd /d "%~dp0"
set "PERMIT_NODE="
if exist "%~dp0engine\node.exe" set "PERMIT_NODE=%~dp0engine\node.exe"
if not defined PERMIT_NODE if exist "%ProgramFiles%\nodejs\node.exe" set "PERMIT_NODE=%ProgramFiles%\nodejs\node.exe"
if not defined PERMIT_NODE if exist "%LOCALAPPDATA%\Programs\nodejs\node.exe" set "PERMIT_NODE=%LOCALAPPDATA%\Programs\nodejs\node.exe"
if not defined PERMIT_NODE if exist "%USERPROFILE%\.cache\codex-runtimes\codex-primary-runtime\dependencies\node\bin\node.exe" set "PERMIT_NODE=%USERPROFILE%\.cache\codex-runtimes\codex-primary-runtime\dependencies\node\bin\node.exe"
if not defined PERMIT_NODE for %%N in (node.exe) do set "PERMIT_NODE=%%~$PATH:N"
if not defined PERMIT_NODE goto neednode
"%PERMIT_NODE%" -e "process.exit(Number(process.versions.node.split('.')[0]) >= 22 ? 0 : 1)"
if errorlevel 1 goto neednode
"%PERMIT_NODE%" "%~dp0accounts\start.mjs"
if errorlevel 1 pause
exit /b
:neednode
echo Permit! needs Node.js 22 or newer. Install the LTS version from https://nodejs.org/
echo Then open Permit.cmd again. No npm install is needed for ChatGPT.
pause
exit /b 1
