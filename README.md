# File Rescue

[Tiếng Việt](README.vi.md) · [Web page](https://pureeye108.github.io/file-rescue/) · [Download](https://github.com/PureEye108/file-rescue/releases/latest)

File Rescue finds deleted photos, videos and documents on hard disks, USB sticks and memory cards, and on drives that were formatted by mistake. Free, offline, no limits, no account.

![File Rescue listing deleted photos with a preview](docs/img/results-en.webp)

## Before anything else

1. **Stop using the drive.** Every new file can land on top of a lost one. Do not save, install or copy anything to it.
2. **Save to another drive.** File Rescue only reads the drive you scan. It refuses to save recovered files onto it.
3. **Copy a weak drive first.** If it clicks, disconnects or is very slow, use “Make a drive copy first” and scan the copy. If it gets worse, turn it off and ask a recovery lab.

## What happened to your files?

| What happened | What to do | What usually comes back |
|---|---|---|
| Deleted, or the Recycle Bin was emptied | Quick scan | The files with their names and folders, if nothing was written over them |
| Card or drive formatted by mistake | Thorough scan | Most files, and most names. The names of the top folders can be gone |
| Windows says the drive must be formatted | Quick scan, then thorough scan | Often everything, with names. Do not let Windows format it |
| The partition disappeared | Thorough scan of the whole disk | The files of the old partitions, with names |
| Deleted from an SSD | Quick scan, soon | Usually nothing. SSDs wipe deleted files within minutes, and no software can undo that |
| Deleted in a phone's own memory | Not possible with this app | Phones do not let any app read their storage directly. A phone's memory card works in a card reader |

## How it works

1. Choose the drive that lost the files.
2. Start with the quick scan. It takes seconds to a few minutes.
3. Tick the files. Click one to see a preview. “Chance” tells how likely it is to be intact.
4. Choose a folder on a different drive and save.

## What it reads

- **Drive formats:** exFAT, NTFS, FAT32, FAT16. On other formats, such as Mac (APFS) and Linux (ext4) drives, files can only be found by content, without names.
- **Photos:** JPG, HEIC, PNG, TIFF, WEBP, PSD and camera RAW: NEF, CR2, CR3, ARW, DNG, RAF, RW2, ORF, PEF.
- **Video and sound:** MP4, MOV, MTS, AVI, MKV, WMV, MP3, WAV, FLAC, M4A, OGG, APE, DSF.
- **Documents:** PDF, Word, Excel, PowerPoint, OpenDocument, EPUB, ZIP, RAR, 7Z.

With the drive's own file list, every kind of file comes back. The list above is for files that are found by content only.

## Downloads

| Your computer | File |
|---|---|
| Windows 10 or 11 | [FileRescue-1.1.0-windows-x64.zip](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-windows-x64.zip) |
| Windows on ARM | [FileRescue-1.1.0-windows-arm64.zip](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-windows-arm64.zip) |
| Mac with Apple chip (M1 and later) | [FileRescue-1.1.0-macos-apple.dmg](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-macos-apple.dmg) |
| Mac with Intel chip | [FileRescue-1.1.0-macos-intel.dmg](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-macos-intel.dmg) |
| Linux, most computers | [FileRescue-1.1.0-linux-x64.AppImage](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-linux-x64.AppImage) |
| Linux on ARM | [FileRescue-1.1.0-linux-arm64.AppImage](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-linux-arm64.AppImage) |
| Practice drive, to try the app safely | [practice-drive.zip](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/practice-drive.zip) |

### The first start

- **Windows:** Unpack the ZIP and open File Rescue. If a blue window appears, choose “More info”, then “Run anyway”. Say Yes to the administrator question: only an administrator may read a drive directly.
- **Mac:** Drag the app to Applications and open it. If it is blocked, open System Settings, Privacy & Security, and choose “Open Anyway”. Then press “Start again as administrator” in the app.
- **Linux:** Allow the AppImage to run (right click, Properties, Executable), open it, and press “Start again as administrator”.

The app is not signed with a paid certificate, so the computer warns you the first time. The checksums of all files are on the release page.

## How it was tested

Before a release, the app must pass on Windows, Mac and Linux machines at GitHub. Each one formats a virtual test drive, writes files to it and deletes them, and every file that comes back is compared with its original, byte for byte.

Quick scan: all 912 deleted files came back with their names and folders, on exFAT, NTFS and FAT32 (on the Mac: exFAT and FAT32). Files from an emptied Windows Recycle Bin came back with their original names.

After a quick format, the thorough scan found 13 or 14 of 14 photos and documents on Windows and Linux, and 11 of 14 on the Mac.

It was also run on more than 40,000 practice drives with random damage, without a crash.

Not tested yet: drives that are physically failing, and cards straight from a camera.

## What it cannot do

- Bring back data that was already overwritten.
- Rebuild a file found only by content when it was stored in several pieces. Large videos from a full drive can come back only in part.
- Open BitLocker or other encrypted drives that are locked. Unlock them first.
- Give back the names of files that Linux deleted from an NTFS drive with its built-in driver. Their content can still be found.
- Rebuild RAID sets or repair broken hardware.

## Command line and building

```
file-rescue-cli drives
file-rescue-cli scan <drive or image> [--deep] [--list files.tsv]
file-rescue-cli recover <drive or image> <folder> [--deep]
file-rescue-cli image <drive> <copy.img>
```

Build with `cargo build --release` (Rust 1.80 or later). `core/` is the recovery engine without any write access to the source, `cli/` the command line, `app/` the window. Tests: `cargo test`, `tests/real_os.py` (as administrator, on a virtual drive it makes itself) and `tests/fuzz.sh`.

Licence: MIT. Fonts: DejaVu Sans (app), Be Vietnam Pro, SIL OFL (web page). Sample photos and the icon are drawn by `make/art.py`.
