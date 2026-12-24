# Lekha

สมุดจดด้วยปากกาสำหรับคอมพิวเตอร์ เขียนด้วย Rust ไฟล์โปรแกรมไฟล์เดียว ข้อมูลอยู่ในเครื่องของคุณ
A pen notebook for the desktop: one small Rust program, with your notes kept in ordinary folders.

## ทำอะไรได้ / Features

- **เขียน** ปากกาหมึกซึม ลูกลื่น พู่กัน ดินสอ ไฮไลต์ รองรับแรงกด ยางลบปลายปากกา และปุ่มบนปากกา
- **แปลงลายมือ** ไทย อังกฤษ และสมการ เป็นข้อความหรือสูตรที่แก้ไขได้ เลือกฟอนต์พิมพ์หรือฟอนต์ลายมือ ทำงานในเครื่องทั้งหมด
- **PDF** นำเข้า เขียนทับ ค้นหาข้อความ และส่งออกเป็น PDF เวกเตอร์
- **จัดระเบียบ** โฟลเดอร์ซ้อนกัน แท็บ รายการโปรด ถังขยะ ค้นหาทั้งคลังรวมลายมือ
- บ่วงเลือก รูปทรงอัตโนมัติ ข้อความ รูปภาพ สติกเกอร์ เทปปิดคำตอบ เลเซอร์ โหมดนำเสนอ อัดเสียงคู่กับเส้นที่เขียน
- กระดาษ 12 แบบ ธีมสว่าง/มืด ภาษาไทย/อังกฤษ ถาดระบบ และอัปเดตที่ตรวจลายเซ็น

ไม่มี: ซิงก์คลาวด์ แก้ไขพร้อมกันหลายคน และผู้ช่วย AI ออนไลน์
Not included: cloud sync, live collaboration, online AI. To sync, point the notes folder at Syncthing,
Dropbox or similar, and avoid editing one notebook on two computers at once.

## ติดตั้ง / Install

Arch: `cd packaging && makepkg -si`

Linux (ผู้ใช้คนเดียว ไม่ต้อง root / current user only):

    cargo build --release
    packaging/install.sh            # packaging/install.sh --remove

Build needs: Rust 1.95+, ALSA, Wayland and xkbcommon headers on Linux.

## เมาส์ปากกา / Tablets

| System | How the pen is read |
|---|---|
| Linux Wayland | `tablet-v2` protocol from the compositor |
| Linux X11 | XInput 2 |
| Windows | Windows Ink (turn it on in the tablet driver) |
| macOS | system tablet events |

Any tablet the system recognises works, VEIKK included; there is no list of models. On Linux, a tablet
that needs its vendor's driver or a newer kernel must work in the system first. *Settings → Pen* shows
the detected device and can print live readings on the page.

## คีย์ลัด / Shortcuts

`P` ปากกา · `N` ดินสอ · `H` ไฮไลต์ · `E` ยางลบ · `S` รูปทรง · `V` บ่วง · `T` ข้อความ · `I` รูป · `K` สติกเกอร์ ·
`B` เทป · `L` เลเซอร์ · `M` เลื่อนหน้า · `1`–`6` สี · `[` `]` ความหนา · `Ctrl+Shift+C` เป็นข้อความ · `Ctrl+Shift+M` เป็นสมการ

เปลี่ยนได้ทั้งหมดในหน้าตั้งค่า / All can be changed in Settings.

## รูปแบบไฟล์ / File format

A notebook is a folder `Name.lekha/` holding `notebook.json`, one gzipped JSON file per page and an
`assets/` folder. Files are replaced atomically. "Lekha file" export is the same folder zipped.

## พัฒนา / Development

    cargo test
    LEKHA_HOME=/tmp/lekha cargo run          # separate settings and notes
    LEKHA_SCRIPT=steps.txt cargo run         # drive the real window; see src/script.rs

See [RELEASING.md](RELEASING.md) and [THIRD-PARTY.md](THIRD-PARTY.md). Licence: MIT or Apache-2.0.
