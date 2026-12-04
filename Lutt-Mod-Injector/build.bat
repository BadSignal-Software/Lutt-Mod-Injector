@echo off
REM Requires the .NET 8 SDK: https://dotnet.microsoft.com/download/dotnet/8.0
dotnet publish LuttInjector.csproj -c Release -r win-x64 --self-contained true ^
  -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -o dist
echo.
echo Built: dist\LuttInjector.exe
pause
