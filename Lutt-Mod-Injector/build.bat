@echo off
REM Requires Rust (stable, MSVC toolchain) only on the machine that BUILDS the exe:
REM https://rustup.rs
cargo build --release
if errorlevel 1 goto :end
if not exist dist mkdir dist
copy /Y target\release\LuttInjector.exe dist\LuttInjector.exe
echo.
echo Built: dist\LuttInjector.exe  (standalone - copy it anywhere, nothing to install)
:end
pause
