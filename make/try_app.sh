#!/bin/bash
# try_app.sh NAME: opens the finished download with the practice drive and takes a picture of the window
set -x; NAME=$1; mkdir -p shots try; (cd try && if command -v 7z > /dev/null; then 7z x -y ../tests/practice-drive.zip > /dev/null; else unzip -qo ../tests/practice-drive.zip; fi); IMG="$PWD/try/practice drive.img"; ls -la try
case $NAME in
windows-*)
  (cd try && 7z x -y ../out/*.zip > /dev/null)
  powershell -NoProfile -Command "Start-Process -FilePath 'try\File Rescue\File Rescue.exe' -ArgumentList '--no-admin','\"$(cygpath -w "$IMG")\"','--go'; Start-Sleep 25; Get-Process WWAHost,UserOOBEBroker,CloudExperienceHostBroker,WebExperienceHostApp -ErrorAction SilentlyContinue | Stop-Process -Force; Get-Process | Where-Object { \$_.MainWindowTitle } | Select-Object Name,MainWindowTitle | Out-String; (New-Object -ComObject Shell.Application).MinimizeAll | Out-Null; Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \$p = Get-Process | Where-Object { \$_.MainWindowTitle -eq 'File Rescue' } | Select-Object -First 1; if (\$p) { Add-Type -Name U -Namespace W -MemberDefinition '[DllImport(\"user32.dll\")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport(\"user32.dll\")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);'; [W.U]::SetWindowPos(\$p.MainWindowHandle, [IntPtr](-1), 0, 0, 1024, 740, 0x40); [W.U]::SetForegroundWindow(\$p.MainWindowHandle) }; Start-Sleep 2; [System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 3; \$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \$i = New-Object System.Drawing.Bitmap \$b.Width, \$b.Height; [System.Drawing.Graphics]::FromImage(\$i).CopyFromScreen(0, 0, 0, 0, \$i.Size); \$i.Save('shots\\$NAME-window.png')" ;;
macos-*)
  hdiutil attach -nobrowse -mountpoint /tmp/frdmg out/*.dmg; cp -R "/tmp/frdmg/File Rescue.app" try/; codesign -v "try/File Rescue.app"
  open "try/File Rescue.app" --args "$IMG" --go; sleep 20; screencapture -x "shots/$NAME-window.png"; pgrep -fl file-rescue ;;
linux-*)
  chmod +x out/*.AppImage; Xvfb :9 -screen 0 1280x800x24 & sleep 2
  DISPLAY=:9 LIBGL_ALWAYS_SOFTWARE=1 out/*.AppImage --appimage-extract-and-run "$IMG" --go & sleep 15; DISPLAY=:9 import -window root "shots/$NAME-window.png"
  tar -C try -xzf out/*.tar.gz; ./try/file-rescue/file-rescue-cli scan "$IMG" --quiet ;;
esac
ls -la shots; true
