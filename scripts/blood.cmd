@echo off
setlocal
for %%I in ("%~dp0..") do set "BLOOD_ROOT=%%~fI"
if not defined BLOOD_PKG_CACHE set "BLOOD_PKG_CACHE=%BLOOD_ROOT%\.blood-pkg-cache"
if defined BLOOD_BIN goto run_blood
set "BLOOD_EXE="
for /f "delims=" %%P in ('where blood.exe 2^>nul') do if not defined BLOOD_EXE set "BLOOD_EXE=%%P"
if not defined BLOOD_EXE (
  echo blood.exe not found; set BLOOD_BIN to its absolute path 1>&2
  exit /b 127
)
set "BLOOD_BIN=%BLOOD_EXE%"
:run_blood
"%BLOOD_BIN%" %*
exit /b %ERRORLEVEL%
