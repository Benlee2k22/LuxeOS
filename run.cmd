@echo off
rem Starts Luxe OS in QEMU. With Rust installed it builds the current source
rem first. Without Rust it starts the ready-made disk in build\virtualbox, the
rem same one that VirtualBox uses. Only one of them can run at a time.
setlocal
cd /d "%~dp0"

set "QEMU=%LUXE_QEMU%"
if not defined QEMU if exist "%ProgramFiles%\qemu\qemu-system-x86_64.exe" set "QEMU=%ProgramFiles%\qemu\qemu-system-x86_64.exe"
if not defined QEMU for %%I in (qemu-system-x86_64.exe) do if not "%%~$PATH:I"=="" set "QEMU=%%~$PATH:I"
if not defined QEMU goto no_qemu

if not exist ".cargo\config.toml" goto prebuilt
where cargo >nul 2>nul
if errorlevel 1 goto prebuilt
cargo xtask run %*
if errorlevel 1 goto failed
exit /b 0

:prebuilt
echo Starting the ready-made disk. Building from source needs Rust and the
echo complete project folder.
set "DISK=build\virtualbox\luxe-os.vdi"
if not exist "%DISK%" goto no_image
for %%I in ("%QEMU%") do set "SHARE=%%~dpIshare"
copy /y "%SHARE%\edk2-i386-vars.fd" "build\firmware-vars.fd" >nul
if errorlevel 1 goto failed
"%QEMU%" -name "Luxe OS" -machine q35 -accel tcg -cpu max -m 512 -smp 2 ^
  -drive "if=pflash,format=raw,unit=0,readonly=on,file=%SHARE%\edk2-x86_64-code.fd" ^
  -drive "if=pflash,format=raw,unit=1,file=build\firmware-vars.fd" ^
  -drive "if=none,id=boot,format=vdi,file=%DISK%" ^
  -device virtio-blk-pci,drive=boot,bootindex=0 ^
  -vga none -device VGA,vgamem_mb=64,edid=on,xres=1280,yres=800 ^
  -nic none -no-reboot -serial stdio
if errorlevel 1 goto failed
exit /b 0

:no_qemu
echo QEMU is not installed. It runs Luxe OS in a window, separate from Windows.
echo.
echo Install it with this command, then run this file again:
echo   winget install SoftwareFreedomConservancy.QEMU
goto failed

:no_image
echo There is no disk in the build folder. Install Rust from https://rustup.rs
echo and run this file again to build one.

:failed
echo.
pause
exit /b 1
