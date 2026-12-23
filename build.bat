@echo off
setlocal
cd /d "%~dp0" || exit /b 1
set "NODE_ENV=production"
if "%CI%"=="1" set "CI=true"
if "%CI%"=="0" set "CI=false"
if defined TAURI_SIGNING_PRIVATE_KEY goto signed
if defined TAURI_SIGNING_PRIVATE_KEY_PATH goto signed

echo Building local installers without updater artifacts.
call pnpm tauri build --no-bundle
if errorlevel 1 goto finish
call pnpm tauri bundle --config src-tauri/tauri.local.conf.json
goto finish

:signed
call pnpm tauri build

:finish
set "result=%errorlevel%"
if not defined CI pause
exit /b %result%