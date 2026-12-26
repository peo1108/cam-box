# Nhóm "Thiết bị": Thiết lập máy mới, Ứng dụng, Màn hình

**Mục tiêu:** sau khi flash/root, làm nốt phần chuẩn bị máy ngay trong Cam Box, không phải mở MDM Root Toolbox cũ.

**Hỏng nếu:** phần flash/root/EDL hiện có bị ảnh hưởng, hoặc đóng màn hình chiếu xong Cam Box không nối lại được máy.

## Người dùng đã quyết

- Đưa các trang Màn hình, Gỡ app, Cài APK, Tiện ích của tool cũ sang Cam Box và xếp lại cho hợp lý.
- Khi đang chiếu màn hình, các chức năng cần máy tạm khóa (phương án A).
- Không làm ADB qua Wi-Fi.

Mọi điểm còn lại trong tài liệu là đề xuất.

## Các cách đã xét

| Cách | Được | Mất |
|---|---|---|
| **A. USB trực tiếp, chỉ bật `adb` khi chiếu (đã chọn)** | Dùng lại kết nối hiện có, không đụng luồng flash/root | Không cài/gỡ app được khi đang chiếu |
| B. Ba trang mới chạy qua ADB server | Vừa chiếu vừa cài, cài qua Wi-Fi | Hai đường kết nối, phải nhả USB trước mỗi lần flash |
| C. Toàn bộ Cam Box qua ADB server | Một đường kết nối | Sửa lớp thiết bị của LTBox, khó kéo cập nhật |

## Menu

| Nhóm | Mục |
|---|---|
| (không tiêu đề) | Bảng điều khiển |
| FIRMWARE | Flash firmware, Cập nhật hệ thống |
| ROOT | Root thiết bị, Gỡ root thiết bị, Tinh chỉnh GPU |
| THIẾT BỊ | **Thiết lập máy mới, Ứng dụng, Màn hình** |
| CÔNG CỤ | Khởi động lại, Nâng cao, Cài đặt, Giới thiệu |

Ba trang mới cần ADB trong hệ thống. Chưa có ADB thì trang vẫn mở, nút chạy bị khóa kèm lý do.

## Thiết lập máy mới

```
[x] Gỡ app rác             danh sách app sẽ gỡ       [Chạy riêng]
[x] Giờ Việt Nam, 24h                                [Chạy riêng]
[x] Tần số quét            165 Hz v  [ ] Khóa cứng   [Chạy riêng]
[x] CH Play                                          [Chạy riêng]
[x] Laban Key                                        [Chạy riêng]
[x] Ngôn ngữ               Tiếng Việt (Lenovo) v     [Chạy riêng]
                                     [Chạy các bước đã chọn]
```

- Chạy theo đúng thứ tự trên; Ngôn ngữ luôn cuối vì phải khởi động lại. Trước khi chạy có hộp xác nhận liệt kê các bước.
- Một bước lỗi thì ghi lại và chạy tiếp; cuối cùng báo từng bước đạt hay lỗi. Mất kết nối thì dừng hẳn.
- Mỗi bước đọc lại giá trị trên máy rồi mới báo thành công.
- **Gỡ app rác:** cùng danh sách và cách gỡ với trang Ứng dụng, giữ dữ liệu (`-k`).
- **Giờ:** `Asia/Ho_Chi_Minh`, tắt tự nhận múi giờ.
- **Tần số quét:** 165/144/120/90/60, chỉ hiện mức máy báo là hỗ trợ; không đọc được thì hiện đủ. Ghi cả `peak_refresh_rate` và `key_all_rates` (thiếu cái sau ZUI kẹt ở 120 Hz). Thứ tự: `key_all_rates`, `min_refresh_rate`, đợi 1 giây, rồi mới `peak_refresh_rate`, vì app `com.zui.pp` của ZUI đặt lại peak về mức cao nhất khi `key_all_rates` đổi; đọc lại, sai thì ghi peak thêm một lần.
- **CH Play:** bật các gói Google có sẵn trong ROM, tải bản thật cài đè lên bản stub. Lệnh cài nêu rõ tên gói (`--pkg com.android.vending`) nên máy từ chối gói khác, và không chép OBB đi kèm. Chữ ký Google chỉ được Android đối chiếu khi máy đã có sẵn CH Play (kể cả bản stub). Sau đó mở mục Ứng dụng trên máy và nhắc bật "Google Basic Services".
- **Laban Key:** cài từ bộ app nếu có thư mục `labankey`; không có thì mở trang CH Play và chờ tối đa 5 phút. Cài xong đặt làm bàn phím mặc định.
- **Ngôn ngữ:** `vi-VNzhzhzh` (mặc định), `vi-VN`, `en-US`, `zh-CN`, hoặc mã tự nhập khớp `^[A-Za-z0-9_,-]+$`. Tùy chọn ghi thêm `persist.sys.locale` (cần root), mặc định tắt. Chờ 3 giây rồi `svc power reboot`; `adb reboot` làm mất giá trị vừa ghi.

## Ứng dụng

**Tab Cài**
- Bộ app hay dùng: mỗi thư mục con trong `<dữ liệu Cam Box>/apps` là một app (base + split). Có nút Mở thư mục và Làm mới. Bộ app cũ 559 MB được chép tay vào đây, không vào repo.
- Danh sách file: chọn hoặc kéo thả `.apk`, `.xapk`, `.apks`, `.apkm`. OBB trong XAPK được đẩy vào `/sdcard/Android/obb/<gói>/`.
- Tùy chọn: cài đè (bật sẵn), hạ cấp, cấp mọi quyền, app thử nghiệm. Bộ app hay dùng luôn cài đè và cấp quyền như tool cũ; cài Chrome xong đặt làm trình duyệt mặc định.
- App nhiều file cài bằng một phiên `pm install-create` / `install-write` / `install-commit`. Lỗi giữa chừng thì `install-abandon` và xóa file tạm trên máy.

**Tab Gỡ**
- Quét rồi hiện danh sách có nhãn: rác, app thường, hệ thống, đã gỡ, được bảo vệ. Có ô tìm, lọc "chỉ app rác" và "ẩn app hệ thống".
- Gỡ, Vô hiệu hóa, Phục hồi các app đã chọn; hộp xác nhận nêu tên app. App rác được chọn sẵn. Luật tên đúng đánh dấu rác dù là app hệ thống hay không; luật tiền tố (tên hãng) và các app phổ biến mà người dùng khắp nơi tự cài từ kho (TikTok, WPS Office, Spotify, app Google tùy chọn...) chỉ đánh dấu app hệ thống, để game và app người dùng tự cài không bị coi là rác. Hộp xác nhận gỡ (cả ở bước gỡ app rác của trang Thiết lập) nói rõ khi có app không thuộc hệ thống: Cam Box không phục hồi được, phải cài lại.
- Gỡ chỉ áp dụng cho user 0. Máy không cho gỡ (Android 17 chặn một số app hệ thống) thì chuyển sang vô hiệu hóa và báo rõ. Phục hồi xử lý được cả hai trường hợp.
- Lưu danh sách đã gỡ ra file để phục hồi sau này.
- Không chọn được app được bảo vệ. Giữ danh sách cũ và thêm Manager của mọi hãng root mà Cam Box hỗ trợ.
- `com.lenovo.ota`, `com.tblenovo.lenovowhatsnew`, `com.lenovo.tbengine` nằm trong danh sách rác (chủ dự án chốt ngày 2026-12-26); trang Cập nhật hệ thống vẫn phục hồi được cả ba.

## Màn hình

- Tùy chọn như cũ: độ phân giải, bitrate, FPS, tắt màn hình máy, giữ thức, hiện điểm chạm, toàn màn hình, âm thanh. Lựa chọn được nhớ.
- **Chỉ có trên Windows** ở bản đầu; hệ khác ẩn mục này.
- Lần đầu dùng, Cam Box tải scrcpy 4.0 bản win64 chính thức từ GitHub, kiểm tra SHA-256 ghim sẵn trong mã rồi giải nén vào thư mục dữ liệu.
- Bắt đầu chiếu: nhả USB, chạy `adb` của gói scrcpy ở cổng riêng (`ANDROID_ADB_SERVER_PORT`, không phải 5037) với khóa ADB của Cam Box (`ADB_VENDOR_KEYS`), rồi mở scrcpy đúng serial đang chọn.
- Phiên chiếu là một thao tác đang chạy của Cam Box, nên flash, root, cài/gỡ và việc dò máy tự khóa. Trang này hiện "Đang chiếu" và nút Đóng, không hiện hộp tiến trình che màn hình.
- Kết thúc khi bấm Đóng, tắt cửa sổ scrcpy, rút cáp hoặc scrcpy lỗi. Luôn tắt `adb` đã bật, chờ cổng USB rảnh rồi dò lại máy.
- Đóng Cam Box khi đang chiếu: kết thúc phiên rồi thoát. Cam Box bị tắt đột ngột: Windows tự tắt cả scrcpy lẫn `adb` đi kèm. Chỉ tắt tiến trình do Cam Box bật.

## Ràng buộc kỹ thuật

- Code mới nằm trong file riêng; file của LTBox chỉ thêm điểm nối, để dễ kéo cập nhật. Thêm mục vào `docs/FORK.md` và `docs/UPSTREAM.md`.
- Chuỗi giao diện có đủ 7 ngôn ngữ và qua được `locale_guards`. Tên app rác là dữ liệu, dùng tên tiếng Anh, không dịch.
- `adb_client` không trả mã thoát của lệnh shell, nên kết quả phải xét từ nội dung trả về hoặc đọc lại giá trị.
- Tên gói, mã ngôn ngữ và đường dẫn phải được kiểm tra hoặc trích dẫn trước khi vào lệnh shell.
- File giải nén từ gói app chỉ được ghi trong thư mục tạm.

## Không làm

ADB qua Wi-Fi, cài/gỡ app khi đang chiếu, đăng nhập bằng KEY, file ghi đè `debloat_list.txt`, và các trang Công cụ, Dump, Backup của tool cũ.

## Kiểm tra

- Test tự động: phân loại gói, danh sách bảo vệ, đọc kết quả `pm`, thứ tự và lỗi của từng bước, gói APK/XAPK, tham số scrcpy, dọn phiên chiếu ở mọi đường kết thúc.
- Trên TB323FU thật: từng bước thiết lập; cài app một file, nhiều file và XAPK; gỡ rồi phục hồi; chiếu qua cáp; đóng chiếu rồi vào EDL bình thường.
- Cần xác nhận sớm trên máy thật, trước khi làm phần còn lại của trang Màn hình: `adb` dùng được khóa của Cam Box, và USB được trả lại sau khi tắt `adb`. Nếu khóa không dùng được, máy hỏi cho phép gỡ lỗi thêm một lần.

## Thứ tự làm

1. Menu, tab Gỡ.
2. Tab Cài.
3. Thiết lập máy mới (dùng lại 1 và 2).
4. Màn hình.

Mỗi phần chạy được và kiểm tra được riêng.
