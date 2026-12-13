@echo off
chcp 65001 >nul
title RustCopilot PRO - сборка exe

echo ========================================
echo   Сборка RustCopilot.exe
echo ========================================
echo.

where python >nul 2>nul
if errorlevel 1 (
    echo [ОШИБКА] Python не найден в PATH.
    echo Установи Python 3.10+ с https://www.python.org/downloads/
    echo При установке отметь "Add Python to PATH".
    pause
    exit /b 1
)

if not exist ".venv" (
    echo [*] Папка .venv не найдена. Создаю окружение...
    python -m venv .venv
    if errorlevel 1 (
        echo [ОШИБКА] Не удалось создать venv.
        pause
        exit /b 1
    )
    echo [*] Устанавливаю зависимости ...
    call .venv\Scripts\activate.bat
    pip install --upgrade pip >nul
    pip install -r requirements.txt
    if errorlevel 1 (
        echo [ОШИБКА] Не удалось установить зависимости. Смотри вывод выше.
        pause
        exit /b 1
    )
) else (
    call .venv\Scripts\activate.bat
)

echo [*] Устанавливаю PyInstaller ...
pip install --upgrade pyinstaller
if errorlevel 1 (
    echo [ОШИБКА] Не удалось установить PyInstaller.
    pause
    exit /b 1
)

echo [*] Чищу старые артефакты ...
if exist build rmdir /s /q build
if exist dist  rmdir /s /q dist

echo [*] Собираю .exe ...
pyinstaller build.spec --noconfirm

if errorlevel 1 (
    echo [ОШИБКА] Сборка не удалась. Смотри вывод выше.
    pause
    exit /b 1
)

echo.
echo ========================================
echo   ГОТОВО: dist\RustCopilot.exe
echo ========================================
echo.
pause