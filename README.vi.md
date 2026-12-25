# File Rescue

[English](README.md) · [Trang web](https://pureeye108.github.io/file-rescue/vi.html) · [Tải về](https://github.com/PureEye108/file-rescue/releases/latest)

File Rescue tìm lại ảnh, video và tài liệu đã xoá trên ổ cứng, USB và thẻ nhớ, kể cả ổ bị format nhầm. Miễn phí, chạy offline, không giới hạn, không cần tài khoản.

![File Rescue liệt kê ảnh đã xoá kèm phần xem trước](docs/img/results-vi.webp)

## Việc cần làm đầu tiên

1. **Ngừng dùng ổ đó.** Mỗi tệp mới có thể ghi đè lên một tệp đã mất. Đừng lưu, cài đặt hay chép gì vào ổ.
2. **Lưu sang ổ khác.** File Rescue chỉ đọc ổ bạn quét và từ chối lưu tệp cứu được lên chính ổ đó.
3. **Ổ yếu thì sao chép trước.** Nếu ổ kêu lách cách, tự ngắt hoặc rất chậm, hãy dùng “Tạo bản sao ổ trước” rồi quét bản sao. Nếu ổ tệ hơn, hãy tắt đi và mang đến nơi cứu dữ liệu chuyên nghiệp.

## Chuyện gì đã xảy ra với tệp của bạn?

| Chuyện đã xảy ra | Cách làm | Thường lấy lại được gì |
|---|---|---|
| Đã xoá, hoặc đã dọn sạch Thùng rác | Quét nhanh | Tệp cùng tên và thư mục, nếu chưa bị ghi đè |
| Format nhầm thẻ hoặc ổ | Quét kỹ | Phần lớn tệp và phần lớn tên. Tên các thư mục ngoài cùng có thể bị mất |
| Windows đòi format ổ | Quét nhanh, rồi quét kỹ | Thường là tất cả, kèm tên. Đừng để Windows format |
| Phân vùng biến mất | Quét kỹ toàn bộ đĩa | Tệp của các phân vùng cũ, kèm tên |
| Đã xoá trên ổ SSD | Quét nhanh, càng sớm càng tốt | Thường là không được gì. SSD tự xoá sạch tệp đã xoá sau vài phút, không phần mềm nào lấy lại được |
| Đã xoá trong bộ nhớ của điện thoại | Ứng dụng này không làm được | Điện thoại không cho ứng dụng nào đọc trực tiếp bộ nhớ. Thẻ nhớ của điện thoại thì đọc được qua đầu đọc thẻ |

## Cách dùng

1. Chọn ổ bị mất tệp.
2. Bắt đầu bằng quét nhanh. Chỉ mất vài giây đến vài phút.
3. Đánh dấu các tệp cần lấy. Bấm vào một tệp để xem trước. Cột “Cơ hội” cho biết khả năng tệp còn nguyên vẹn.
4. Chọn một thư mục trên ổ khác rồi lưu.

## Đọc được những gì

- **Định dạng ổ:** exFAT, NTFS, FAT32, FAT16. Với định dạng khác, như ổ của Mac (APFS) và Linux (ext4), chỉ tìm được tệp theo nội dung, không có tên.
- **Ảnh:** JPG, HEIC, PNG, TIFF, WEBP, PSD và ảnh RAW: NEF, CR2, CR3, ARW, DNG, RAF, RW2, ORF, PEF.
- **Video và âm thanh:** MP4, MOV, MTS, AVI, MKV, WMV, MP3, WAV, FLAC, M4A, OGG, APE, DSF.
- **Tài liệu:** PDF, Word, Excel, PowerPoint, OpenDocument, EPUB, ZIP, RAR, 7Z.

Khi danh sách tệp của ổ vẫn còn, mọi loại tệp đều lấy lại được. Danh sách trên dành cho tệp chỉ tìm được theo nội dung.

## Tải về

| Máy của bạn | Tệp |
|---|---|
| Windows 10 hoặc 11 | [FileRescue-1.1.0-windows-x64.zip](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-windows-x64.zip) |
| Windows chip ARM | [FileRescue-1.1.0-windows-arm64.zip](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-windows-arm64.zip) |
| Mac chip Apple (M1 trở lên) | [FileRescue-1.1.0-macos-apple.dmg](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-macos-apple.dmg) |
| Mac chip Intel | [FileRescue-1.1.0-macos-intel.dmg](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-macos-intel.dmg) |
| Linux, đa số máy | [FileRescue-1.1.0-linux-x64.AppImage](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-linux-x64.AppImage) |
| Linux chip ARM | [FileRescue-1.1.0-linux-arm64.AppImage](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/FileRescue-1.1.0-linux-arm64.AppImage) |
| Ổ tập, để dùng thử an toàn | [practice-drive.zip](https://github.com/PureEye108/file-rescue/releases/download/v1.1.0/practice-drive.zip) |

### Lần mở đầu tiên

- **Windows:** Giải nén tệp ZIP rồi mở File Rescue. Nếu hiện cửa sổ màu xanh, chọn “More info”, rồi “Run anyway”. Bấm Yes khi Windows hỏi quyền quản trị: chỉ quản trị viên mới được đọc ổ trực tiếp.
- **Mac:** Kéo ứng dụng vào Applications rồi mở. Nếu bị chặn, vào System Settings, Privacy & Security, chọn “Open Anyway”. Sau đó bấm “Mở lại với quyền quản trị” trong ứng dụng.
- **Linux:** Cho phép tệp AppImage chạy (bấm chuột phải, Properties, Executable), mở ra, rồi bấm “Mở lại với quyền quản trị”.

Ứng dụng chưa có chứng thư trả phí nên máy sẽ cảnh báo ở lần mở đầu. Mã kiểm tra (checksum) của mọi tệp có trên trang phát hành.

## Đã kiểm tra thế nào

Trước khi phát hành, ứng dụng phải chạy đạt trên các máy Windows, Mac và Linux của GitHub. Mỗi máy tự format một ổ thử ảo, ghi tệp vào rồi xoá đi, và mỗi tệp lấy lại được đều được so với bản gốc, từng byte một.

Quét nhanh: lấy lại đủ 912 tệp đã xoá, đúng tên và đúng thư mục, trên exFAT, NTFS và FAT32 (trên Mac: exFAT và FAT32). Tệp trong Thùng rác Windows đã dọn sạch cũng trở lại với tên gốc.

Sau khi format nhanh, quét kỹ tìm được 13 đến 14 trên 14 ảnh và tài liệu trên Windows và Linux, 11 trên 14 trên Mac.

Ứng dụng cũng đã chạy trên hơn 40.000 ổ thử bị làm hỏng ngẫu nhiên mà không lần nào bị treo hay thoát đột ngột.

Chưa thử với ổ hỏng phần cứng thật và thẻ nhớ lấy thẳng từ máy ảnh.

## Những gì không làm được

- Lấy lại dữ liệu đã bị ghi đè.
- Ghép lại tệp chỉ tìm được theo nội dung nhưng nằm rải rác nhiều mảnh. Video lớn trên ổ gần đầy có thể chỉ lấy lại được một phần.
- Mở ổ BitLocker hoặc ổ mã hoá đang khoá. Hãy mở khoá trước.
- Lấy lại tên của tệp bị Linux xoá trên ổ NTFS bằng trình điều khiển có sẵn. Nội dung vẫn có thể tìm được.
- Dựng lại RAID hoặc sửa phần cứng hỏng.

Giấy phép: MIT.
