@echo off
rem Builds the release exe, packs it into dist\multiseat-com.zip and publishes it: the service installs it when its version in Cargo.toml is newer.
cargo build --release || exit /b 1
if not exist dist mkdir dist
copy /y target\release\multiseat-com.exe dist\ >nul || exit /b 1
tar -a -cf dist\multiseat-com.zip -C dist multiseat-com.exe || exit /b 1
echo dist\multiseat-com.zip
set "to=%ProgramFiles%\multiseat-com\update"
if not exist "%to%\" exit /b 0
rem Under another name first, so that the service never sees half a file.
copy /y dist\multiseat-com.exe "%to%\multiseat-com.tmp" >nul || exit /b 1
move /y "%to%\multiseat-com.tmp" "%to%\multiseat-com.exe" >nul || exit /b 1
echo %to%\multiseat-com.exe
