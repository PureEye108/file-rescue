#!/bin/bash
# package.sh NAME TARGET: puts the finished download into out/
set -euo pipefail
NAME=$1; B=target/$2/release; V=$(grep -m1 '^version' app/Cargo.toml | cut -d'"' -f2); mkdir -p out pack
docs() { cp README.md "$1/README.md"; cp README.vi.md "$1/README.vi.md"; cp LICENSE "$1/LICENSE.txt"; }
case $NAME in
windows-*)
  D="pack/File Rescue"; mkdir -p "$D"; cp $B/file-rescue.exe "$D/File Rescue.exe"; cp $B/file-rescue-cli.exe "$D/"; docs "$D"
  (cd pack && 7z a -tzip -mx=9 "../out/FileRescue-$V-$NAME.zip" "File Rescue" > /dev/null) ;;
macos-*)
  A="pack/dmg/File Rescue.app/Contents"; mkdir -p "$A/MacOS" "$A/Resources"; cp $B/file-rescue $B/file-rescue-cli "$A/MacOS/"
  I=pack/icon.iconset; mkdir -p $I; for s in 16 32 128 256 512; do sips -z $s $s app/assets/icon.png --out $I/icon_${s}x$s.png > /dev/null; sips -z $((s*2)) $((s*2)) app/assets/icon.png --out $I/icon_${s}x$s@2x.png > /dev/null; done
  iconutil -c icns $I -o "$A/Resources/icon.icns"
  cat > "$A/Info.plist" <<X
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>File Rescue</string><key>CFBundleDisplayName</key><string>File Rescue</string>
<key>CFBundleIdentifier</key><string>art.pureeye.filerescue</string><key>CFBundleExecutable</key><string>file-rescue</string>
<key>CFBundleIconFile</key><string>icon</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$V</string><key>CFBundleVersion</key><string>$V</string>
<key>LSMinimumSystemVersion</key><string>11.0</string><key>NSHighResolutionCapable</key><true/>
<key>NSRemovableVolumesUsageDescription</key><string>File Rescue reads the drive you choose to find lost files.</string>
</dict></plist>
X
  codesign --force --deep -s - "pack/dmg/File Rescue.app"; docs pack/dmg; ln -s /Applications pack/dmg/Applications
  for i in 1 2 3; do hdiutil create -volname "File Rescue" -srcfolder pack/dmg -ov -format UDZO "out/FileRescue-$V-$NAME.dmg" && break; sleep 5; done; ls out/*.dmg ;;
linux-*)
  D=pack/file-rescue; mkdir -p $D; cp $B/file-rescue $B/file-rescue-cli $D/; docs $D; tar -C pack -czf "out/FileRescue-$V-$NAME.tar.gz" file-rescue
  A=pack/AppDir; mkdir -p $A/usr/bin; cp $B/file-rescue $B/file-rescue-cli $A/usr/bin/; cp app/assets/icon.png $A/file-rescue.png; ln -s file-rescue.png $A/.DirIcon
  printf '[Desktop Entry]\nType=Application\nName=File Rescue\nComment=Get back deleted or lost files\nComment[vi]=Lấy lại tệp đã xoá hoặc đã mất\nExec=file-rescue\nIcon=file-rescue\nCategories=Utility;System;\nTerminal=false\n' > $A/file-rescue.desktop
  printf '#!/bin/sh\nH="$(dirname "$(readlink -f "$0")")"\nif [ "$1" = cli ]; then shift; exec "$H/usr/bin/file-rescue-cli" "$@"; fi\nexec "$H/usr/bin/file-rescue" "$@"\n' > $A/AppRun; chmod +x $A/AppRun
  R=$(uname -m); curl -fsSL --retry 5 -o pack/tool "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$R.AppImage"; chmod +x pack/tool
  ARCH=$R pack/tool --appimage-extract-and-run $A "out/FileRescue-$V-$NAME.AppImage" ;;
esac
ls -la out
