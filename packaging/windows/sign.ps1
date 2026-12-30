# sign.ps1 <file>...   Signs files with $RUNNER_TEMP\signing.pfx and PFX_PASSWORD. Used by CI only.
$ErrorActionPreference = 'Stop'
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" |
    Sort-Object FullName | Select-Object -Last 1
& $signtool.FullName sign /f "$env:RUNNER_TEMP\signing.pfx" /p $env:PFX_PASSWORD `
    /fd sha256 /tr http://timestamp.digicert.com /td sha256 @args
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
