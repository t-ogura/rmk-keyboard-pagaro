@echo off
cd /d "%~dp0"
viewer\slint-viewer.exe --backend winit-software --auto-reload demo.slint
if errorlevel 1 pause
