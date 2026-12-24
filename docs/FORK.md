# Cam Box: khác biệt so với LTBox

- Tách từ LTBox v3.4.0, commit `6655c7e4` (2026-12-22).
- Remote: `origin` = `peo1108/cam-box`, `upstream` = `miner7222/LTBox`.
- Phiên bản Cam Box đánh số riêng, bắt đầu từ 1.0.0.

## Thay đổi

| Thay đổi | Ở đâu |
|---|---|
| Nhà cung cấp root Cam Kernel SU (LKM): nhận `*_camsu.ko` và `caminit-*`, tên trong ramdisk là `camsu.ko` | `crates/ltbox-patch/src/ksu.rs`, `src/root_pipeline/` |
| Cam Kernel SU chế độ GKI cho TB323FU: tự tải kernel, kiểm tra `boot` gốc, đóng gói như `camd` | `crates/ltbox-patch/src/cam_gki.rs`, `crates/ltbox-gui/src/{model/wizard,update,view,workers}/root.rs` |
| Danh sách phiên bản của Cam đưa bản ổn định mới nhất lên đầu | `crates/ltbox-core/src/github.rs`, `crates/ltbox-gui/src/update/root.rs` |
| Cam đứng đầu nhóm KernelSU và mang nhãn khuyên dùng | `crates/ltbox-gui/src/root_choice.rs` |
| Tên, icon, ID ứng dụng, thư mục dữ liệu, repo tự cập nhật | bảng dưới |
| Bỏ README tiếng Hàn/Trung, icon động macOS 26 | `READMEs/`, `misc/macos/AppIcon.icon` |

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
2. Đẩy tag `v<phiên bản>` trùng với `Cargo.toml`. CI build và tạo bản nháp.
   - LTBox từng dùng các tag `v1.4` đến `v1.7.2`, và bản clone cũ có thể còn giữ chúng. Trước khi tạo tag, chạy `git tag -l v<phiên bản>`; nếu có thì đó là tag của LTBox, xóa ở máy bằng `git tag -d v<phiên bản>`.
3. Kiểm tra rồi bấm Publish. Từ lúc đó app tự cập nhật mới thấy bản mới.

Scoop, Homebrew, APT và YUM chưa bật: workflow tự bỏ qua khi chưa có secret (xem `packaging/README.md`).
