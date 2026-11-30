@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-windows-installer.ps1"
pause
