# Cam Box

Công cụ desktop để flash và chỉnh sửa firmware cho máy tính bảng Lenovo, tích hợp sẵn [Cam Kernel SU](https://github.com/peo1108/Cam-Kernel-SU). Viết bằng Rust, chạy trên Windows và Linux.

[![Build](https://img.shields.io/github/actions/workflow/status/peo1108/cam-box/rust-ci.yml?branch=main&label=build)](https://github.com/peo1108/cam-box/actions/workflows/rust-ci.yml)
[![License: GPLv3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)

Cam Box là bản fork độc lập của [LTBox](https://github.com/miner7222/LTBox) (tác giả miner7222). Đây không phải bản phát hành chính thức của LTBox: lỗi của Cam Box xin báo ở [repo này](https://github.com/peo1108/cam-box/issues), đừng báo cho tác giả gốc.

**[Tải về](https://github.com/peo1108/cam-box/releases) · [Báo lỗi](https://github.com/peo1108/cam-box/issues) · [Hướng dẫn của LTBox (tiếng Anh)](https://miner7222.github.io/ltbox/en/index.html)**

## Trước khi dùng

> [!WARNING]
> Sửa firmware có thể làm máy không khởi động được, mất dữ liệu hoặc mất bảo hành. Phần mềm không kèm bảo đảm nào, bạn tự chịu rủi ro khi dùng.

- Kiểm tra **đúng mã model**, vùng firmware và hướng dẫn cho máy trước khi flash.
- Sao lưu dữ liệu quan trọng và giữ lại các bản sao lưu do Cam Box tạo.
- Đọc kỹ màn hình xác nhận trước khi bắt đầu.

## Khác gì so với LTBox

- **Cam Kernel SU** có sẵn trong nhóm KernelSU (chế độ LKM, thêm GKI cho TB322FC, TB323FU và TB324ZC), đứng đầu và được khuyên dùng. Bản ổn định mới nhất luôn đứng đầu danh sách phiên bản.
  - TB323FU có hai kernel GKI để chọn: **Thường** (kernel gốc của ROM, chỉ thêm Cam; mặc định) và **Vá lỗi** (thêm các bản vá bảo mật, chống treo, chống khựng; còn thử nghiệm). Chọn Vá lỗi thì danh sách chỉ hiện các bản phát hành có kernel đó.
  - Kernel GKI cho TB324ZC (Y700 Wuji) đã chạy được trên máy thật, và cần Cam Kernel SU **1.2.8-beta.8 trở lên** (bản thử nghiệm; bản ổn định 1.2.7 chưa có). Kernel trong bản đó làm từ ROM **2.0.10.165**; máy có kernel gốc khác thì Cam Box dừng trước khi ghi.
  - Kernel GKI cho TB322FC (Y700 Gen4) cần Cam Kernel SU **1.2.8-beta.12 trở lên** (bản thử nghiệm), làm từ ROM **1.5.10.063**; máy có kernel gốc khác thì Cam Box dừng trước khi ghi. Có cả bản Thường và Vá lỗi (bản Vá lỗi của máy này không có phần chống khựng). **Cả hai chưa chạy thử trên máy thật**: chỉ cài khi có sẵn cách ghi lại `boot` gốc.
- Cài song song được với LTBox: tên file, thư mục dữ liệu và ID ứng dụng đều riêng.
- Tự cập nhật từ repo này, không lấy bản của LTBox.
- Thêm ba trang cho máy đang bật: **Thiết lập máy mới**, **Ứng dụng** và **Màn hình** (chỉ trên Windows).
- Menu bên trái xếp theo nhóm: Firmware, Root, Thiết bị và Công cụ.

Danh sách đầy đủ: [docs/FORK.md](docs/FORK.md). Cách kéo cập nhật từ bản gốc: [docs/UPSTREAM.md](docs/UPSTREAM.md).

## Thiết bị hỗ trợ

**TB320FC, TB321FU, TB322FC, TB323FU, TB324ZC, TB376FC, TB390FU, TB391FC, TB520FU và TB710FU.** Tính năng tùy model, firmware và chế độ kết nối:

| Nhóm máy | Giới hạn |
| --- | --- |
| TB376FC / TB390FU / TB391FC | Không root, gỡ root, chỉnh GPU hay cứu boot. Thông tin rollback chỉ đọc. |
| TB323FU / TB324ZC | Không có cứu boot và chuyển vùng AVB. |

## Tính năng

| Việc | Khả năng |
| --- | --- |
| Flash firmware | Chuẩn bị và flash firmware, xử lý vùng và rollback theo model, chọn giữ hoặc xóa dữ liệu. |
| Root và gỡ root | Cam Kernel SU, KernelSU, KernelSU Next, BakaSU, Magisk, APatch, SKRoot Lite; khôi phục ảnh gốc đã sao lưu. |
| Cập nhật hệ thống | Tắt hoặc bật lại OTA; cứu boot trên máy hỗ trợ. |
| Chỉnh GPU | Sửa bảng xung và điện áp bằng KonaBess trên máy hỗ trợ. |
| Nâng cao | Chuyển vùng PRC/ROW, đổi mã quốc gia, xem và sửa AVB/rollback, đọc ghi phân vùng qua EDL, giải mã file `.x`. |
| Thiết lập máy mới | Gỡ app rác, đặt giờ Việt Nam kiểu 24h, chọn tần số quét, bật CH Play, cài Laban Key và đổi ngôn ngữ; chạy riêng từng bước hoặc các bước đã chọn. |
| Ứng dụng | Cài file `.apk`, `.xapk`, `.apks`, `.apkm` và bộ app hay dùng; gỡ, vô hiệu hóa và phục hồi app trên máy. |
| Màn hình | Chiếu và điều khiển màn hình máy qua cáp USB bằng [scrcpy](https://github.com/Genymobile/scrcpy). Chỉ có trên Windows. |

Ba trang cuối cần máy đang chạy Android, đã bật gỡ lỗi USB và cho phép máy tính này.

- **Chiếu màn hình:** lần đầu dùng, Cam Box tải scrcpy 4.0 từ GitHub nên cần có mạng. Trong lúc chiếu, các chức năng khác cần đến máy (flash, root, cài/gỡ app, thiết lập, khởi động lại) tạm khóa cho đến khi bạn đóng phiên chiếu.
- **Bộ app hay dùng:** tạo trong thư mục `apps` mỗi app một thư mục con rồi chép các file `.apk` của app vào (bộ này không nhận `.xapk`, `.apks`, `.apkm`). Nút **Mở thư mục** ở tab Cài mở đúng chỗ; trên Windows là `%LOCALAPPDATA%\cambox\apps` và Linux là `~/.local/share/cambox/apps`.
- Bộ app hay dùng luôn cài đè và được cấp mọi quyền. Thư mục có chữ `chrome` trong tên: cài xong Chrome thành trình duyệt mặc định. Thư mục tên `labankey` được bước Laban Key dùng.
- Bước Laban Key tự cài rồi đặt Laban Key làm bàn phím mặc định. Không có thư mục `labankey` thì Cam Box tải Laban Key từ APKPure; tải không được mới mở CH Play để bạn bấm cài trên máy.
- Bước CH Play cần ROM có sẵn các gói Google. Nếu máy chỉ có bản CH Play rút gọn, Cam Box tải bản đầy đủ từ APKPure. Xong bước này, bật "Google Basic Services" trên máy.
- Bước Ngôn ngữ khởi động lại máy.

**Windows mới cài báo lỗi `-1073741515` khi cài driver Qualcomm:** máy thiếu Visual C++ Runtime. Vào **Cài đặt → Kết nối thiết bị → Visual C++ Runtime**, bấm **Cài đặt** rồi cài lại driver. Cam Box tải các bản còn thiếu từ Microsoft.

## Build từ mã nguồn

Cần [Rust](https://rustup.rs/) và bộ công cụ C++: Visual Studio C++ Build Tools cùng Windows SDK trên Windows, hoặc các thư viện liệt kê trong [workflow CI](.github/workflows/rust-ci.yml) trên Linux. Trên Windows phải dùng toolchain MSVC.

```sh
git clone https://github.com/peo1108/cam-box.git
cd cam-box
cargo build --release --locked -p ltbox-gui
```

File chạy là `target/release/cambox` (`cambox.exe` trên Windows). Các crate giữ tên `ltbox-*` để dễ kéo cập nhật từ bản gốc.

Trước khi gửi thay đổi:

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

## Ghi công

Phần lớn mã nguồn là của [miner7222](https://github.com/miner7222) và những người đóng góp cho [LTBox](https://github.com/miner7222/LTBox). LTBox cảm ơn những người sau đã chia sẻ phát hiện và hướng dẫn:

- **Anonymous [ㅇㅇ](https://gall.dcinside.com/board/lists?id=tabletpc)**
- **[갓파더](https://ppomppu.co.kr/zboard/view.php?id=androidtab&page=1&divpage=38&no=197457)**
- **[limzei89](https://note.com/limzei89/n/nd5217eb57827)**
- **[hitin911](https://xdaforums.com/m/hitin911.12861404/)**
- **[corrupt3904](https://gall.dcinside.com/mgallery/board/view/?id=andtabcus&no=20290)**

## Giấy phép

[GPL-3.0-or-later](LICENSE), giống LTBox. Thành phần bên thứ ba giữ giấy phép riêng của chúng.
