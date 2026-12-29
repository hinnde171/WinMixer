param(
    [switch]$NoAutostart,
    [switch]$NoLaunch
)

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$version = '1.0.0'
$downloadUrl = 'https://github.com/hinnde171/WinMixer/releases/latest/download/WinMixer.exe'
$installDir = Join-Path $env:LOCALAPPDATA 'Programs\WinMixer'
$exePath = Join-Path $installDir 'WinMixer.exe'
$uninstallScript = Join-Path $installDir 'uninstall.ps1'
$startMenuDir = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
$shortcutPath = Join-Path $startMenuDir 'WinMixer.lnk'
$runKeyPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$uninstallKeyPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\WinMixer'

Write-Host "Installing WinMixer v$version..." -ForegroundColor Cyan

# Stop any running instance before updating the binary
Get-Process -Name 'WinMixer' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

New-Item -ItemType Directory -Path $installDir -Force | Out-Null

# Download latest release binary
Write-Host "Downloading WinMixer.exe from GitHub Releases..."
$tempExe = Join-Path $installDir 'WinMixer.exe.tmp'
Invoke-WebRequest -Uri $downloadUrl -OutFile $tempExe -UseBasicParsing
Move-Item -Path $tempExe -Destination $exePath -Force

# Write uninstaller script
$uninstallContent = @'
$ErrorActionPreference = 'SilentlyContinue'
$installDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$shortcutPath = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\WinMixer.lnk'
$runKeyPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$uninstallKeyPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\WinMixer'

Get-Process -Name 'WinMixer' -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

Remove-Item -Path $shortcutPath -Force
Remove-ItemProperty -Path $runKeyPath -Name 'WinMixer'
Remove-Item -Path $uninstallKeyPath -Recurse -Force

# Schedule folder removal after this script exits
$cmd = "timeout /t 1 /nobreak >nul & rmdir /s /q `"$installDir`""
Start-Process -FilePath 'cmd.exe' -ArgumentList "/c $cmd" -WindowStyle Hidden
Write-Host 'WinMixer has been uninstalled.' -ForegroundColor Green
'@
Set-Content -Path $uninstallScript -Value $uninstallContent -Encoding UTF8

# Create Start Menu shortcut
New-Item -ItemType Directory -Path $startMenuDir -Force | Out-Null
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($shortcutPath)
$shortcut.TargetPath = $exePath
$shortcut.WorkingDirectory = $installDir
$shortcut.IconLocation = "$exePath,0"
$shortcut.Description = 'Lightweight native Windows 11 volume mixer'
$shortcut.Save()

# Register per-user uninstall entry in Windows Settings -> Installed apps
New-Item -Path $uninstallKeyPath -Force | Out-Null
Set-ItemProperty -Path $uninstallKeyPath -Name 'DisplayName' -Value 'WinMixer'
Set-ItemProperty -Path $uninstallKeyPath -Name 'DisplayVersion' -Value $version
Set-ItemProperty -Path $uninstallKeyPath -Name 'Publisher' -Value 'hinnde171'
Set-ItemProperty -Path $uninstallKeyPath -Name 'InstallLocation' -Value $installDir
Set-ItemProperty -Path $uninstallKeyPath -Name 'DisplayIcon' -Value $exePath
Set-ItemProperty -Path $uninstallKeyPath -Name 'UninstallString' -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$uninstallScript`""
Set-ItemProperty -Path $uninstallKeyPath -Name 'NoModify' -Type DWord -Value 1
Set-ItemProperty -Path $uninstallKeyPath -Name 'NoRepair' -Type DWord -Value 1
Set-ItemProperty -Path $uninstallKeyPath -Name 'EstimatedSize' -Type DWord -Value 330

# Configure autostart (enabled by default unless -NoAutostart is passed)
if (-not $NoAutostart) {
    if (-not (Test-Path $runKeyPath)) {
        New-Item -Path $runKeyPath -Force | Out-Null
    }
    Set-ItemProperty -Path $runKeyPath -Name 'WinMixer' -Value "`"$exePath`""
}

Write-Host "WinMixer installed to $installDir" -ForegroundColor Green
if (-not $NoLaunch) {
    Start-Process -FilePath $exePath -WorkingDirectory $installDir
    Write-Host 'WinMixer is running. Drag its speaker icon out of the ^ tray overflow onto the taskbar for 1-click access.' -ForegroundColor Yellow
}
