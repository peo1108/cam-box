# Cam Box: khác biệt so với LTBox

- Tách từ LTBox v3.4.0, commit `6655c7e4` (2026-12-22).
- Remote: `origin` = `peo1108/cam-box`, `upstream` = `miner7222/LTBox`.
- Phiên bản Cam Box đánh số riêng, bắt đầu từ 1.0.0.

## Thay đổi

| Thay đổi | Ở đâu |
|---|---|
| Nhà cung cấp root Cam Kernel SU (LKM): nhận `*_camsu.ko` và `caminit-*`, tên trong ramdisk là `camsu.ko` | `crates/ltbox-patch/src/ksu.rs`, `src/root_pipeline/` |
| Cam Kernel SU chế độ GKI cho TB323FU và TB324ZC: tự tải kernel, kiểm tra `boot` gốc, đóng gói như `camd` | `crates/ltbox-patch/src/cam_gki.rs`, `crates/ltbox-gui/src/{model/wizard,update,view,workers}/root.rs` |
| Danh sách phiên bản của Cam đưa bản ổn định mới nhất lên đầu | `crates/ltbox-core/src/github.rs`, `crates/ltbox-gui/src/update/root.rs` |
| Cam đứng đầu nhóm KernelSU và mang nhãn khuyên dùng | `crates/ltbox-gui/src/root_choice.rs` |
| Tên, icon, ID ứng dụng, thư mục dữ liệu, repo tự cập nhật | bảng dưới |
| Trang Thiết lập máy mới, Ứng dụng, Màn hình | bảng [Công cụ thiết bị](#công-cụ-thiết-bị) |
| Menu bên trái chia nhóm, khai báo trong `NAV_SECTIONS` (thay `NAV_MAIN` và `NAV_TOOLS`) | `crates/ltbox-gui/src/{navigation.rs,view/chrome.rs}` |
| Bỏ README tiếng Hàn/Trung, icon động macOS 26 | `READMEs/`, `misc/macos/AppIcon.icon` |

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

## Tên

| Dùng cho | Giá trị |
|---|---|
| Tên hiển thị | `Cam Box` |
| File chạy, gói, thư mục dữ liệu và cài đặt | `cambox` |
| File phát hành, bundle macOS | `CamBox-<nền tảng>-v<phiên bản>`, `CamBox.app` |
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

Nếu cần macOS, chạy thủ công **Actions → Rust CI → Run workflow** trên tag đó. Khi kiểm thử đạt, đính kèm file `.tar.gz` Universal và `.sha256` từ artifact macOS vào bản nháp trước khi Publish. Homebrew chỉ chạy khi bản phát hành có gói macOS.

Scoop, Homebrew, APT và YUM chưa bật: workflow tự bỏ qua khi chưa có secret (xem `packaging/README.md`).
