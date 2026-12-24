# Sao lưu firmware

**Mục tiêu:** lưu firmware đang chạy trên máy thành một thư mục mà Flash firmware và Flash firmware đơn giản nạp lại được, để cứu lại chính máy đó khi vọc hỏng.

**Hỏng nếu:** bản lưu báo thành công nhưng flash lại không được, hoặc luồng flash hiện có bị ảnh hưởng.

## Người dùng đã quyết

- Chỉ thêm sao lưu cả firmware. Trích xuất và flash phân vùng giữ nguyên trong Nâng cao.
- Không làm trang khôi phục; dùng hai chế độ flash hiện có.
- Sao lưu được ROM đang chạy dù máy ở slot A hay B, kể cả sau OTA.
- Không thêm mục menu. Trang Flash firmware có công tắc hai nút, kiểu Kernel | Userspace trong Cài đặt, để chọn Flash hoặc Sao lưu.

Mọi điểm còn lại là đề xuất.

## Các cách đã xét

| Cách | Được | Mất |
|---|---|---|
| **A. Đọc từng phân vùng, tự tạo rawprogram từ GPT của máy (đề xuất)** | Hai chế độ flash nhận ngay; không cần firmware gốc | Phải tạo XML và kiểm tra kỹ |
| B. Dùng rawprogram của firmware gốc làm khuôn | XML có sẵn | Bắt người dùng có đúng bộ firmware gốc |
| C. Lưu nguyên từng LUN | Đủ nhất | Kéo theo dữ liệu người dùng; hai chế độ flash không nhận |

## Giao diện

```
Flash firmware   <mô tả bước>                    [ Flash | Sao lưu ]
(1) Loader ── (2) Kiểm tra ── (3) Xác nhận ── (4) Sao lưu
```

- Công tắc ở góc phải thanh tiêu đề, dùng lại `settings_segmented_control`. Mặc định là Flash.
- Tiêu đề trang đổi thành "Sao lưu firmware" khi chọn Sao lưu. Tên mục ở menu giữ nguyên.
- Đổi công tắc không làm mất lựa chọn ở bên kia. Công tắc khóa khi đang quét, flash hoặc sao lưu.
- Bước Loader: chọn loader EDL và thư mục lưu.
- Bước Kiểm tra: vào EDL, đọc GPT, hiện model (nếu biết), slot, dung lượng cần và ổ trống.
- Bước Xác nhận: nhắc OTA phải cài xong, bản lưu chỉ dành cho chính máy này.
- Đủ chuỗi cho mọi ngôn ngữ app đang hỗ trợ.

## Nội dung bản lưu

Mỗi lần tạo một thư mục mới `<model>_<thời gian>/`:

- `image/`: loader (cả các file mà manifest Sahara tham chiếu), ảnh phân vùng, GPT chính và phụ của từng LUN, `rawprogram<LUN>.xml`.
- `device-private/`: `persist`, `devinfo`, `oemowninfo`, `proinfo`, `modemst1`, `modemst2`, `fsg`, `fsc` và các phân vùng riêng tương tự nếu có. XML không tham chiếu tới các file này.
- `manifest.json`: model, fingerprint, slot, thời gian, kích thước và SHA-256 từng file.

Quy tắc:

- Lưu slot đang chạy và các phân vùng không chia slot thuộc firmware. Trong XML, ảnh luôn nhắm vào `_a`; `_b` có `filename=""`.
- `userdata`, `metadata`, và các phân vùng riêng hoặc tạm có trong XML với `filename=""`, đúng vị trí và số sector. Nhờ vậy tùy chọn xóa/giữ dữ liệu của Flash firmware vẫn chạy.
- Phân vùng lạ không nằm trong danh sách phân loại: vẫn đọc vào `device-private/`, không tự flash, và báo trong nhật ký.
- Tên file theo firmware gốc ở những chỗ luồng flash cần: `boot.img`, `vendor_boot.img`, `vbmeta.img`, `vbmeta_system.img`, `abl.elf`, `init_boot.img`. Nhãn trùng ở nhiều LUN phải ra tên file khác nhau.
- `super` lưu một file thô, không đặt tên dạng `super_N.img`.
- GPT giữ nguyên bố cục của máy, không kèm file patch. Máy chạy slot A thì ghi nguyên; slot B xem mục dưới.

## Máy đang chạy slot B

Hai chế độ flash luôn đưa máy về slot A và vá các phân vùng `_a`. Vì vậy bản lưu từ slot B được chuyển thành firmware slot A ngay khi sao lưu; luồng flash không phải sửa.

- Ảnh đọc từ `<tên>_b` được gắn vào `<tên>_a`, gồm cả bootloader ở LUN riêng. Hai phân vùng phải cùng số sector, nếu không thì dừng.
- `super`: mỗi slot có bản metadata riêng, và bản của slot A đã cũ sau OTA. Lấy bản của slot đang chạy (B), đổi hậu tố `_a`/`_b` trong tên phân vùng logic và tên nhóm, tính lại checksum, rồi ghi vào mọi bản chính và dự phòng. Dữ liệu ROM không đổi.
- GPT: với cặp `_a`/`_b` cùng LUN, trả type GUID thật về `_a` nếu `_a` đang mang GUID của slot không chạy, và xóa cờ slot về 0 như firmware gốc. Cặp nằm khác LUN (`xbl` ở LUN 1 và 2) giữ nguyên. Tính lại CRC.
- Bản GPT phụ của mọi máy được dựng lại từ bản chính, không đọc từ cuối đĩa.
- Chỉ sửa trên file trong máy tính, không ghi vào thiết bị. `manifest.json` ghi slot gốc là B.
- Đọc lại `super` và GPT đã sửa: slot A phải có đủ phân vùng logic, slot B phải rỗng.

Không lưu cả hai slot: `super` chỉ chứa một ROM đầy đủ. Trong firmware gốc TB323FU 2.0.11.043, các phân vùng logic `_a` chiếm khoảng 15 GB, `_b` là 0. Slot còn lại sau OTA chỉ còn boot và bootloader cũ, không khởi động được.

Phương án đã loại: giữ nguyên slot B trong bản lưu. Khi đó phải sửa cả hai luồng flash để ghi và khởi động slot B.

## Điều kiện chặn

- Không xác định được slot đang chạy: dừng.
- Metadata của `super` có định dạng lạ, hoặc slot không chạy vẫn còn phân vùng logic có dữ liệu: dừng.
- `misc` báo bản OTA chưa hợp nhất: dừng ở bước Kiểm tra, nhắc khởi động vào Android và chờ hoàn tất. Không đọc được trạng thái: cảnh báo ở bước Xác nhận. Phân vùng `-cow` trong `super` không tính là OTA dở, vì Android giữ nó lại tới lần cập nhật sau.
- Không đủ ổ trống cho tổng dung lượng, hoặc ổ đích là FAT32: dừng trước khi đọc.
- Thiếu GPT của một LUN mà máy có: dừng.

## Hoàn tất và lỗi

- Đọc vào thư mục có hậu tố `.incomplete`, chưa có `rawprogram*.xml`. XML chỉ được ghi sau khi đọc đủ mọi file.
- Sau đó chạy chính bộ chọn XML và bộ kiểm tra firmware của luồng flash trên thư mục. Qua hết mới bỏ hậu tố và báo thành công.
- Lỗi bất kỳ: giữ thư mục `.incomplete`, báo phân vùng lỗi, khởi động lại máy như luồng trích xuất hiện có.
- Sao lưu chỉ đọc, không gửi lệnh ghi hay xóa nào.

## Giới hạn

- Khoảng 22 GB trên TB323FU, riêng `super` 20 GB.
- RPMB, và vì vậy chỉ số rollback lưu trong máy, không nằm trong bản lưu.
- Flash firmware đơn giản giữ nguyên dữ liệu. Nếu dữ liệu đến từ bản hệ thống mới hơn, máy có thể không khởi động được; khi đó dùng Flash firmware và chọn xóa dữ liệu.
- Bản lưu mang GPT của máy, không dùng cho máy khác.

## Kiểm thử

- Phân loại phân vùng và XML tạo ra, dựng từ GPT của TB322 và TB323.
- XML tạo ra đi qua `collect_firmware_sources_for_flash` và bước lập kế hoạch flash ở cả ba chế độ: giữ dữ liệu, xóa dữ liệu, nguyên gói.
- Không file nào trong `device-private/` được XML tham chiếu.
- Chuyển slot B sang A trên `super` và GPT mẫu: đọc lại đúng, checksum đúng, dữ liệu ROM không đổi.
- Không rõ slot, thiếu ổ trống, đọc lỗi giữa chừng: không ra thư mục flash được.
- Trên máy thật, một lần từ slot A và một lần từ slot B sau OTA: sao lưu, flash lại bằng cả hai chế độ, máy khởi động được và IMEI còn nguyên. Cần người dùng thực hiện.

## Đã chốt khi lên kế hoạch

- Phân vùng có slot đều là firmware. Phân vùng không slot theo bảng trong kế hoạch.
- `efisp`: có dữ liệu thì flash lại; rỗng thì chỉ giữ chỗ, để Flash firmware tự xử lý như với firmware gốc. Nếu có dữ liệu mà ABL của slot đang chạy không nạp `efisp` thì cũng chỉ giữ chỗ, dữ liệu lưu vào `device-private/`: Flash firmware từ chối gói có `efisp` đi kèm ABL như vậy.
- Máy chạy slot B mà sau khi chuyển vẫn còn phân vùng `_a` mang GUID "không chạy" thì bước Kiểm tra từ chối, vì GPT đó làm máy không khởi động được từ slot A.
- Bản lưu mà Flash firmware không nhận ngay vẫn là thành công, kèm một dòng giải thích: khóa ký lạ, `boot` hoặc `vbmeta_system` không có dữ liệu AVB đọc được, hoặc phải tự chọn ABL có nạp `efisp`.
- Trạng thái OTA đọc từ `misc` qua EDL, không cần Fastboot hay ADB.
