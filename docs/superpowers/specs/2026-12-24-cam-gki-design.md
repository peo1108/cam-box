# Cam Kernel SU ở chế độ GKI

**Mục tiêu:** root bằng kernel GKI của Cam ngay trong trình hướng dẫn, không phải tự tìm file.

**Phạm vi:** TB323FU. Không gồm bản `gkifix` (beta), TB522FU (Cam Box chưa hỗ trợ máy này), kênh nightly (không có kernel GKI).

## Cách làm

Đã chọn: Cam Box tự tải `gki-<target>-<ver>.json` và `.Image.xz` từ bản phát hành, kiểm tra và đóng gói như `camd`.
Đã loại: đưa kernel qua đường AnyKernel3 có sẵn (không kiểm tra `boot` gốc); dùng ảnh `boot` dựng sẵn (chỉ đúng một ROM).

1. Bước chọn kernel có thẻ Cam Kernel SU; chọn file riêng vẫn dùng được. Chọn cái này thì bỏ cái kia.
2. Trước EDL: tải Manager và kernel của mọi ROM thuộc máy này, kiểm tra `kernel_sha256`.
3. Sau khi đọc `boot`: nhận khi sha256 cả ảnh bằng `stock_boot_sha256`, hoặc sha256 của kernel trong đó bằng `stock_kernel_sha256`. Không khớp thì dừng trước khi ghi.
4. Đóng gói: chỉ đổi kernel, `kernel_size` và footer AVB; chữ ký GKI và vbmeta giữ nguyên từng byte.

Bản 1.2.7 trở về trước không có `stock_kernel_sha256`, nên chỉ nhận đúng ROM 2.0.11.043 và 2.0.12.088.

`boot` đã vá không được nhận: phải gỡ root (khôi phục `boot` gốc) trước khi cài bản khác.
