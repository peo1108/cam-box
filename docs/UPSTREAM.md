# Kéo cập nhật từ LTBox

Cách đưa bản LTBox mới vào Cam Box mà không mất phần riêng. Cam Box khác LTBox ở đâu: xem [FORK.md](FORK.md).

## Lần đầu trên máy mới

    git remote add upstream https://github.com/miner7222/LTBox.git
    git remote set-url --push upstream DISABLED
    git config push.followTags false
    git config rerere.enabled true

Dòng 2 và 3 chặn lỡ tay đẩy sang LTBox hoặc đẩy tag. Dòng 4 để Git nhớ cách bạn đã gỡ xung đột.

Trên Windows phải dùng toolchain MSVC. Nếu mặc định là GNU, đặt biến này trong Git Bash trước khi chạy `cargo` (số phiên bản lấy trong `rust-toolchain.toml`):

    export RUSTUP_TOOLCHAIN=1.100.1-x86_64-pc-windows-msvc

## 1. Xem có gì mới

    git fetch upstream --no-tags
    git log --oneline main..upstream/main
    git merge-tree --write-tree --name-only main upstream/main

Lệnh cuối merge nháp trong bộ nhớ, không sửa gì. Có xung đột thì nó in tên file.

Luôn dùng `--no-tags`: LTBox và Cam Box đều đặt tag `v*`, mà đẩy tag `v*` lên `origin` là CI tạo bản phát hành.

## 2. Merge trên nhánh riêng

    git switch main
    git pull --ff-only
    git switch -c sync/ltbox
    git merge upstream/main

Muốn lấy đúng một bản phát hành, ví dụ v3.5.0, thì thay lệnh cuối bằng:

    git fetch --no-tags upstream refs/tags/v3.5.0
    git merge FETCH_HEAD

Dùng merge, không rebase và không squash. Nếu không, lần sau Git sẽ bắt gỡ lại các xung đột cũ.

Muốn làm lại từ đầu khi đang gỡ dở: `git merge --abort`.

## 3. Gỡ xung đột

Danh sách này lấy từ merge thử với các bản LTBox cũ (v3.3.5 đến v3.3.9), thêm các file nối của công cụ thiết bị.

| File | Cách gỡ |
|---|---|
| `Cargo.toml` | Giữ `version` của Cam Box, còn lại lấy của LTBox. |
| `Cargo.lock` | Lấy bản của LTBox: `git checkout --theirs Cargo.lock`, rồi `cargo update --workspace`. |
| `README.md` | Giữ của Cam Box: `git checkout --ours README.md`. Thêm máy hoặc tính năng mới bằng tay. |
| `READMEs/*`, `misc/macos/*`, `packaging/homebrew/*` | Cam Box đã xóa: `git rm` lại. |
| `crates/ltbox-gui/lang/*.json` | Giữ cả hai phía, xếp khóa theo ABC. Chuỗi mới có chữ LTBox thì đổi thành Cam Box, trừ `about_description`. |
| `.github/workflows/*`, `packaging/` | Lấy logic của LTBox, giữ tên `cambox` / `CamBox` / `io.github.peo1108.CamBox`, bỏ các phần macOS và Homebrew. |
| `app_paths.rs`, `downloader.rs`, `install_source.rs`, `driver/linux.rs`, `self_update.rs` | Lấy logic mới, giữ tên và thư mục `cambox`. |
| `crates/ltbox-gui/src/main.rs` | Giữ `UPDATE_REPO = "peo1108/cam-box"`. Sai chỗ này thì app tự cập nhật thành LTBox. |
| `root_pipeline/{mod,ksu,apk}.rs`, `ksu.rs`, `update/root.rs`, `view/root.rs`, `workers/root.rs` | Giữ cả hai phía, rồi đối chiếu mục 4. |
| `crates/ltbox-patch/src/lib.rs`, `view/components/icons.rs`, `main_tests.rs` | Giữ dòng của cả hai phía. |
| File nối của công cụ thiết bị (xem [FORK.md](FORK.md#công-cụ-thiết-bị)) | Giữ cả hai phía, rồi đối chiếu mục 4. |

## 4. Phần Cam không được mất

Merge không báo xung đột vẫn có thể làm hỏng các điểm này.

**LKM**
- Cam dùng `camsu.ko`, hãng khác dùng `kernelsu.ko`. Tên lấy từ `RootProvider::ksu_module_name()`; LTBox thêm chỗ nào ghi cứng `kernelsu.ko` thì xem lại chỗ đó.
- Cam lấy `*_camsu.ko` và `caminit-*` từ bản phát hành.
- `Provider::CamKernelSU` đứng đầu nhóm KernelSU và là mục duy nhất được khuyên dùng.

**GKI** (`crates/ltbox-patch/src/cam_gki.rs`)
- `cam_gki` có giá trị thì `stage_root_payload` tải kernel Cam, `stage_root_manager_apk` tải Manager, và `build_patched_artifacts` gọi `cam_gki::patch_boot`.
- `boot` không khớp bản gốc thì phải dừng trước khi ghi.
- Bước AVB sau đó không được làm đổi ảnh: với GBL chỉ gọi `preserve_stock_vbmeta`. LTBox sửa bước này thì chạy lại test so ảnh ở mục 5.
- LTBox bỏ GBL hoặc `gki_root` của TB323FU hoặc TB324ZC thì phải xem lại cả luồng.

**Khi LTBox thêm máy mới:** chỉ thêm vào `MODELS` trong `cam_gki.rs` khi Cam có phát hành kernel GKI cho máy đó.

**Công cụ thiết bị**
- LTBox thêm trang (`View`) mới thì đặt nó vào `NAV_SECTIONS` trong `navigation.rs`; `NAV_MAIN` và `NAV_TOOLS` không còn. Test `sidebar_sections_follow_the_workflow` trong `main_tests.rs` cũng phải liệt kê trang đó.
- Mọi biến thể `Message` mới phải được phân loại trong `update/device_poll_gate.rs` và `update/self_update_gate.rs`.
- Lỗi của một thao tác đi qua `report_operation_error`, không gán thẳng `operation_error`. Nhờ `View::is_device_tool()`, lỗi của công cụ thiết bị không lên trang kết quả flash/root.
- Trang kết quả hỏi `operation.result_running()`, không phải `operation.is_running()`; nút ở chân trang đi qua `result_action`. `is_running()` chỉ để hỏi máy có đang bận không.

## 5. Kiểm tra

    cargo fmt --all -- --check
    cargo test --workspace --locked
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo clippy -p ltbox-gui --features demo --all-targets --locked -- -D warnings

Tìm tên LTBox lọt vào (kết quả đúng: chỉ có `about_description` của 7 ngôn ngữ):

    git grep -n "LTBox" -- crates/ltbox-gui/lang .github packaging misc

Xem LTBox có thêm chỗ nào ghi cứng tên module không (chạy trên nhánh `sync/ltbox`):

    git diff main HEAD -- crates | grep "^+.*kernelsu\.ko"

Nếu `locale_guards` báo thiếu chữ trong font: đổi từ khác, hoặc tạo lại font theo hướng dẫn trong thông báo lỗi.

### Test cần file thật

CI không chạy các test này. Chạy khi LTBox có sửa phần root, AVB hoặc tải file.

Tải kernel GKI thật từ GitHub:

    cargo test -p ltbox-patch --lib live_release_kernels -- --ignored

So ảnh GKI từng byte với ảnh của Cam. Thư mục cần bốn file, lấy từ `gki/out` của Cam Kernel SU:

| Tên trong thư mục | File gốc |
|---|---|
| `stock.img` | `y700g5-088-stock/boot_b.img` |
| `kernel.json` | `gki-y700g5-088-<bản>.json` |
| `kernel.xz` | `gki-y700g5-088-<bản>.Image.xz` |
| `reference.img` | `cam-gki-y700g5-088-<bản>.img` |

    LTBOX_CAM_GKI_FIXTURE=D:/fixtures/gki088 cargo test -p ltbox-patch --lib matches_cams_own_image -- --ignored

Vá LKM trên `init_boot` thật: xem đầu file `crates/ltbox-patch/tests/cam_init_boot_fixture.rs`.

Cuối cùng, mở app xem màn hình Root, và root thử một máy thật trước khi phát hành.

## 6. Đưa vào main

1. Thêm một dòng vào bảng "Lịch sử" dưới đây rồi commit trên nhánh `sync/ltbox`.
2. Gộp và đẩy, không kèm tag:

        git switch main
        git merge --ff-only sync/ltbox
        git push origin main

3. Chờ CI đạt rồi mới phát hành (xem [FORK.md](FORK.md#phát-hành)).

## Khi Cam Kernel SU đổi cách phát hành

Cam Box dựa vào các tên sau. Đổi bên Cam thì phải sửa bên này, nếu không root sẽ báo không tìm thấy file.

| Cam phát hành | Cam Box đọc ở |
|---|---|
| Manager `*-release.apk` | `root_pipeline/apk.rs` |
| `<KMI>_camsu.ko`, `caminit-*` | `root_pipeline/ksu.rs` |
| `gki-<target>-<bản>.json` và `.Image.xz` cùng tên | `cam_gki.rs` |
| Trường JSON: `target`, `model`, `rom`, `cam_version`, `kernel_sha256`, `stock_boot_sha256`, `stock_kernel_sha256`, `variant` | `cam_gki.rs` |
| Workflow `build-manager.yml` (nightly) và `release.yml` | `root_pipeline/mod.rs` |

`camd` đổi luật nhận `boot` gốc hoặc cách đóng gói (`userspace/camd/src/gki.rs`, `gki_pack.rs`) thì sửa `cam_gki.rs` theo.

## Lịch sử

| Ngày | LTBox | Ghi chú |
|---|---|---|
| 2026-12-24 | v3.4.0, `6655c7e4` | Điểm tách |
