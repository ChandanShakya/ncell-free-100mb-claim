@echo off
rem Install ncell-free-100mb-claim on Windows (wrapper around install.ps1).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
pause
