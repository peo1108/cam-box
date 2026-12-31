# Cam Box: khác biệt so với LTBox

- Tách từ LTBox v3.4.0, commit `6655c7e4` (2026-12-22).
- Remote: `origin` = `peo1108/cam-box`, `upstream` = `miner7222/LTBox`.
- Phiên bản Cam Box đánh số riêng, bắt đầu từ 1.0.0.

## Thay đổi

| Thay đổi | Ở đâu |
|---|---|
| Nhà cung cấp root Cam Kernel SU (LKM): nhận `*_camsu.ko` và `caminit-*`, tên trong ramdisk là `camsu.ko` | `crates/ltbox-patch/src/ksu.rs`, `src/root_pipeline/` |
| Cam Kernel SU chế độ GKI cho TB322FC, TB323FU và TB324ZC: tự tải kernel, kiểm tra `boot` gốc, đóng gói như `camd` | `crates/ltbox-patch/src/cam_gki.rs`, `crates/ltbox-gui/src/{model/wizard,update,view,workers}/root.rs` |
| Danh sách phiên bản của Cam đưa bản ổn định mới nhất lên đầu | `crates/ltbox-core/src/github.rs`, `crates/ltbox-gui/src/update/root.rs` |
| Cam đứng đầu nhóm KernelSU và mang nhãn khuyên dùng | `crates/ltbox-gui/src/root_choice.rs` |
| Tên, icon, ID ứng dụng, thư mục dữ liệu, repo tự cập nhật | bảng dưới |
| Sao lưu firmware đang chạy thành thư mục flash lại được | mục [Sao lưu firmware](#sao-lưu-firmware) |
| Tự điền loader EDL: loader từng model nằm trong `loaders/<MODEL>/`, được nhúng vào file chạy và bung ra thư mục dữ liệu khi mở app | `crates/ltbox-gui/{loaders,build.rs}`, `crates/ltbox-gui/src/loader.rs`, `src/app/loader.rs` |
| Nút cài trọn bộ Visual C++ Runtime (2005 đến v14) trong Cài đặt, chỉ có trên Windows | `crates/ltbox-device/src/driver/windows/vc_runtime.rs`, `crates/ltbox-gui/src/{view,update}/settings.rs` |
| Trang Thiết lập máy mới, Ứng dụng, Màn hình | bảng [Công cụ thiết bị](#công-cụ-thiết-bị) |
| Menu bên trái chia nhóm, khai báo trong `NAV_SECTIONS` (thay `NAV_MAIN` và `NAV_TOOLS`) | `crates/ltbox-gui/src/{navigation.rs,view/chrome.rs}` |
| Bỏ README tiếng Hàn/Trung | `READMEs/` |
| Không phát hành cho macOS: bỏ phần build, đóng gói và Homebrew, giữ nguyên code macOS của LTBox để dễ merge | `misc/macos/`, `packaging/homebrew/`, `.github/workflows/` |

## Công cụ thiết bị

File mới:

| File | Nội dung |
|---|---|
| `crates/ltbox-device/src/tools/{mod,packages,package_rules}.rs` | Lệnh shell qua `DeviceShell`, quét/gỡ/vô hiệu hóa/phục hồi app, danh sách app rác và app được bảo vệ |
| `crates/ltbox-device/src/tools/install.rs` | Cài APK, gói nhiều file, OBB, bộ app hay dùng |
| `crates/ltbox-device/src/tools/{setup,play,setup_tests}.rs` | Các bước thiết lập máy mới và test |
| `crates/ltbox-device/src/mirror/{mod,session,job}.rs` | Tải scrcpy (phiên bản và SHA-256 ghim trong `mod.rs`), phiên chiếu, job object của Windows |
| `crates/ltbox-gui/src/{model,update,view,workers}/{apps,setup,mirror}.rs` | Ba trang giao diện |
| `crates/ltbox-gui/src/device_tools_settings.rs` | Lựa chọn được nhớ |

Điểm nối trong file của LTBox:

| File | Phần thêm |
|---|---|
| `crates/ltbox-device/src/lib.rs`, `Cargo.toml` | Khai báo `tools`, `mirror`; thêm feature của `windows-sys` |
| `crates/ltbox-device/src/adb.rs` | Chờ cổng USB được trả lại sau phiên chiếu |
| `crates/ltbox-gui/src/main.rs`, `{model,view,workers,update}/mod.rs` | Khai báo module; `update/mod.rs` còn chuyển message đến ba trang |
| `crates/ltbox-gui/src/message.rs`, `update/{device_poll_gate,self_update_gate}.rs` | Message `Setup`, `Apps`, `Mirror`, `FilesDropped` và cách phân loại chúng |
| `crates/ltbox-gui/src/app/mod.rs`, `settings_store.rs` | Trạng thái ba trang, lưu lựa chọn, nhận file kéo thả |
| `crates/ltbox-gui/src/app/operation.rs`, `operation_execution.rs` | Công cụ thiết bị không ghi đè kết quả flash/root (`View::is_device_tool()`, `report_operation_error`, `result_running()`) |
| `crates/ltbox-gui/src/view/{sysupdate,abl_analysis,advanced,reboot}.rs`, `widgets.rs` | Trang kết quả và trang Khởi động lại khóa nút, ghi lý do khi đang có thao tác chạy |
| `crates/ltbox-gui/src/{navigation.rs,view/chrome.rs,update/navigation.rs,update/window.rs}` | Ba mục menu, menu chia nhóm, mở trang, hộp xác nhận, đóng cửa sổ khi đang chiếu |
| `crates/ltbox-gui/src/view/{settings.rs,components/review.rs}` | Dùng chung nút chọn phân đoạn; sửa một chú thích |
| `crates/ltbox-gui/src/{demo.rs,main_tests.rs}` | Cảnh demo và test menu |
| `crates/ltbox-gui/{lang/*.json,fonts/lucide.toml}` | Chuỗi giao diện và ba icon |

## Giao diện tranh vẽ

Cam Box chỉ có một giao diện: chế độ sáng dùng tranh màu nước, chế độ tối dùng tranh đêm sao. Mục chọn màu nhấn của LTBox đã bỏ; màu nhấn trong cấu hình cũ bị bỏ qua.

| File | Nội dung |
|---|---|
| `crates/ltbox-gui/src/painting.rs` | Bảng màu, độ trong của các lớp, phông tiêu đề, lớp tranh nền |
| `crates/ltbox-gui/src/brush.rs` | Nét cọ của nút, dòng lựa chọn, thanh chọn và công tắc (mặt trời, ngôi sao), sinh bằng SVG theo kích thước |
| `crates/ltbox-gui/src/paper.rs` | Tờ giấy xé của popup: 6 kiểu mép xé, gập góc, lỗ đục, băng dính, bóng đổ |
| `crates/ltbox-gui/src/transition.rs` | Hiệu ứng mở trang (cọ quét), popup (giấy cuộn), thông báo; tắt bằng công tắc "Chuyển động" trong Cài đặt, không theo hệ điều hành |
| `crates/ltbox-gui/assets/paintings/` | Hai bức tranh và `paint.py` để vẽ lại |
| `crates/ltbox-gui/fonts/baloo/` | Baloo 2, phông giao diện cho tiếng Việt, Anh và Pháp |
| `crates/ltbox-gui/fonts/display/` | Charmonman (sáng) và Grechen Fuemen (tối), chỉ cho tên trang và tên máy |

Các file của LTBox (`theme.rs`, `view/`, `widgets.rs`, `sidebar_wave.rs`, `quick.rs`, `focus_button.rs`) chỉ gọi hàm trong `painting.rs` và `brush.rs`, không đổi bố cục.

## Sao lưu firmware

Công tắc Flash | Sao lưu ở trang Flash firmware. Bản lưu được Flash firmware và Flash firmware đơn giản nhận như firmware gốc. Thiết kế: [spec](superpowers/specs/2026-12-25-firmware-backup-design.md).

| File | Nội dung |
|---|---|
| `crates/ltbox-device/src/firmware_backup/{mod,gpt,xml}.rs` | Phân loại phân vùng, kế hoạch đọc, ảnh GPT, `rawprogram<LUN>.xml` |
| `crates/ltbox-device/src/edl/backup_read.rs` | Đọc sector và phân vùng qua Firehose; đọc lại sector cuối vì USB có thể làm hỏng nó |
| `crates/ltbox-patch/src/super_metadata.rs` | Kiểm tra metadata của `super`, đổi slot B thành A |
| `crates/ltbox-gui/src/{model/wizard,update,view,workers}/firmware_backup.rs` | Công tắc, bốn bước, hai worker |

Hai chế độ flash không bị sửa. Chúng luôn đưa máy về slot A, nên ROM chạy ở slot B được chuyển thành firmware slot A ngay trong bản lưu.

Giới hạn:

- Bản lưu nặng khoảng 22 GB trên TB323FU, riêng `super` 20 GB.
- RPMB và chỉ số rollback lưu trong đó không nằm trong bản lưu.
- Flash firmware đơn giản giữ dữ liệu người dùng. Nếu dữ liệu đến từ hệ thống mới hơn thì máy có thể không khởi động; khi đó dùng Flash firmware và chọn xóa dữ liệu.
- Bản lưu mang GPT và dữ liệu riêng của máy, không dùng cho máy khác.
- ROM ký bằng khóa lạ, hoặc có `boot`/`vbmeta_system` không đọc được dữ liệu AVB, có thể chỉ dùng được với Flash firmware đơn giản. Khi đó nhật ký ghi rõ lý do.

## Tên

| Dùng cho | Giá trị |
|---|---|
| Tên hiển thị | `Cam Box` |
| File chạy, gói, thư mục dữ liệu và cài đặt | `cambox` |
| File phát hành | `CamBox-<nền tảng>-v<phiên bản>` |
| ID ứng dụng | `io.github.peo1108.CamBox` |
| Repo cập nhật (`UPDATE_REPO`) | `peo1108/cam-box` |

Cố ý giữ nguyên: tên crate `ltbox-*`, biến môi trường `LTBOX_*`, chú thích trong mã, và các thư viện của miner7222 (`avbtool-rs`, `magiskboot-rs`, `kptools-rs`, `gbl_root_baldur`). Đổi chúng chỉ làm merge khó hơn.

## Kéo cập nhật từ LTBox

Xem [UPSTREAM.md](UPSTREAM.md).

## Phát hành

1. Tăng `version` trong `Cargo.toml`, chạy `cargo update --workspace`, commit lên `main`.
2. Đẩy tag `v<phiên bản>` trùng với `Cargo.toml`. CI tạo bản nháp cho Windows và Linux (x86_64 và ARM64).
   - LTBox từng dùng các tag `v1.4` đến `v1.7.2`, và bản clone cũ có thể còn giữ chúng. Trước khi tạo tag, chạy `git tag -l v<phiên bản>`; nếu có thì đó là tag của LTBox, xóa ở máy bằng `git tag -d v<phiên bản>`.
3. Kiểm tra rồi bấm Publish. Từ lúc đó app tự cập nhật mới thấy bản mới.

Scoop, APT và YUM chưa bật: workflow tự bỏ qua khi chưa có secret (xem `packaging/README.md`).
