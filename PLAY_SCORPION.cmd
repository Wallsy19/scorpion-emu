@echo off
rem Scorpion EMU: starts the title with this fork's settings.
rem Put this file, victory.exe and (on Windows 10) its D3D12 folder next to
rem game_scarlett_master.exe, then double-click it. See README.md.
rem   PLAY_SCORPION.cmd preload   builds every shader and pipeline first, with these same
rem                               settings (the cache is keyed by them), then starts the title.
setlocal
cd /d "%~dp0"
if not exist "%~dp0victory.exe" (
    echo victory.exe is not next to this file. See README.md, "How to run it".
    pause
    exit /b 1
)
if not exist "%~dp0game_scarlett_master.exe" (
    echo game_scarlett_master.exe is not next to this file: put this file in the title's folder.
    pause
    exit /b 1
)
set "PRELOAD="
if /i "%~1"=="preload" set "PRELOAD=--preload"
rem Change 2560x1440 to your display's size (for example 1920x1080).
"%~dp0victory.exe" play "%~dp0game_scarlett_master.exe" --series-s --res 1440 %PRELOAD% ^
    --set VICTORY_CARD_BUFFERS_MIN_KB=64 ^
    --set VICTORY_DISPLAY_MODE=2560x1440 ^
    --set VICTORY_CARD_AWAKE=0 ^
    --set VICTORY_ALLOCATOR_TRIM=1 ^
    --set VICTORY_BUDGET_PACK=1
