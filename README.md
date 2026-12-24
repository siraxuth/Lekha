<p align="center"><img src="assets/icon-256.png" width="112" alt=""></p>
<h1 align="center">Lekha</h1>
<p align="center">
สมุดจดด้วยปากกาสำหรับคอมพิวเตอร์ ใช้ได้ทั้ง Linux, macOS และ Windows<br>
เขียนไทย อังกฤษ และสมการ แล้วให้โปรแกรมจัดเป็นลายมือสวย ๆ ให้ ข้อมูลทั้งหมดอยู่ในเครื่องของคุณ
</p>
<p align="center">
<a href="https://github.com/siraxuth/Lekha/actions"><img src="https://github.com/siraxuth/Lekha/actions/workflows/build.yml/badge.svg" alt="build"></a>
</p>
<p align="center"><b><a href="#ติดตั้ง">ติดตั้ง</a> · <a href="#เริ่มใช้">เริ่มใช้</a> · <a href="#ทำอะไรได้">ทำอะไรได้</a> · <a href="#เมาส์ปากกา">เมาส์ปากกา</a> · <a href="#คีย์ลัด">คีย์ลัด</a> · <a href="#แก้ปัญหา">แก้ปัญหา</a> · <a href="#english">English</a></b></p>

![หน้าจดของ Lekha](docs/light.png)

## ติดตั้ง

เปิดเทอร์มินัล วางบรรทัดเดียว แล้วกด Enter

**Linux ทุก distro และ macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/siraxuth/Lekha/main/install.sh | sh
```

**Windows 10 / 11** (PowerShell)

```powershell
irm https://raw.githubusercontent.com/siraxuth/Lekha/main/install.ps1 | iex
```

ใช้ Command Prompt หรือกด <kbd>Win</kbd>+<kbd>R</kbd> ให้วางบรรทัดนี้แทน ส่วน Git Bash ใช้คำสั่ง `curl` ด้านบนได้เลย

```bat
powershell -c "irm https://raw.githubusercontent.com/siraxuth/Lekha/main/install.ps1 | iex"
```

เสร็จแล้วเปิด **Lekha** จากเมนูแอป (Windows และ macOS จะเปิดให้เอง)

ตัวติดตั้งจะเลือกไฟล์ให้ตรงกับเครื่อง ตรวจค่า SHA-256 แล้ววางไว้ในโฟลเดอร์ของผู้ใช้ จึงไม่ต้องใช้สิทธิ์ผู้ดูแล
มีกรณีเดียวที่ขอ `sudo` คือ Linux ที่ยังไม่มีไลบรารีเสียง ALSA และจะแสดงคำสั่งให้เห็นก่อน

| ระบบ | ไฟล์สำเร็จรูป | ติดตั้งไว้ที่ |
|---|---|---|
| Linux x86_64, ARM64 (glibc 2.28 ขึ้นไป: Arch, Ubuntu, Debian, Fedora, openSUSE, Mint ฯลฯ) | มี | `~/.local/bin/lekha` |
| Linux แบบอื่น (Alpine/musl, CPU อื่น) | build จาก source ให้ ถ้ามี [Rust](https://rustup.rs) | `~/.local/bin/lekha` |
| macOS 11 ขึ้นไป, Apple Silicon และ Intel | มี | `~/Applications/Lekha.app` |
| Windows 10 / 11 | มี | `%LOCALAPPDATA%\Programs\Lekha` |

<details>
<summary><b>อัปเดต ลบออก เลือกเวอร์ชัน หรือ build เอง</b></summary>

**อัปเดต** กดในโปรแกรมที่ *ตั้งค่า → เกี่ยวกับ* หรือรันคำสั่งติดตั้งซ้ำ

**ลบออก** สมุดและการตั้งค่าจะยังอยู่

```sh
curl -fsSL https://raw.githubusercontent.com/siraxuth/Lekha/main/install.sh | sh -s -- --remove
```
```powershell
$env:LEKHA_REMOVE=1; irm https://raw.githubusercontent.com/siraxuth/Lekha/main/install.ps1 | iex
```

**เลือกเวอร์ชัน**

```sh
curl -fsSL https://raw.githubusercontent.com/siraxuth/Lekha/main/install.sh | LEKHA_VERSION=0.2.0 sh
```

**build เอง** ต้องมี Rust 1.95 ขึ้นไป บน Linux ต้องมี header ของ ALSA, Wayland และ xkbcommon ด้วย

```sh
git clone https://github.com/siraxuth/Lekha.git
cd Lekha
cargo build --release
packaging/install.sh          # Linux; ลบออกด้วย packaging/install.sh --remove
```

Arch ทำเป็นแพ็กเกจได้ด้วย `cd packaging && makepkg -si`
</details>

## เริ่มใช้

1. กด **+ สร้าง** ตั้งชื่อ แล้วเลือก *หน้ากระดาษ* หรือ *ไม่รู้จบ* กับลายกระดาษที่ชอบ
2. ไปที่ *ตั้งค่า → ตัวอ่านลายมือ* แล้วกดดาวน์โหลด ทำครั้งเดียว หลังจากนั้นใช้ได้โดยไม่ต้องต่อเน็ต
   (ข้อความไทย/อังกฤษราว 105 MB และสมการราว 21 MB)
3. เขียนได้เลย หยุดมือราวหนึ่งวินาที แล้วสิ่งที่เขียนจะถูกจัดให้สวย
4. ไม่ถูกใจ กด <kbd>Ctrl</kbd>+<kbd>Z</kbd> ลายมือเดิมจะกลับมา

ถ้าอยากเก็บลายมือล้วน ๆ ให้ปิดปุ่ม **สวยอัตโนมัติ** บนแถบเครื่องมือ

![สร้างสมุดใหม่](docs/new.png)

## ทำอะไรได้

### เขียนแล้วสวยเอง

![ซ้าย: ตอนเขียน ขวา: หลังหยุดมือ](docs/before-after.png)

*ซ้ายคือตอนเขียน ขวาคือหลังหยุดมือ (ภาพนี้ใช้เส้นที่จำลองขึ้น)*

- **ตัวหนังสือและตัวเลข** ไทยและอังกฤษกลายเป็นฟอนต์ลายมือ เลือกได้ 4 แบบ และแก้ไขต่อได้เหมือนข้อความ
- **สมการ** เช่น เศษส่วน ยกกำลัง ราก และอินทิกรัล ถูกจัดเรียงแบบในหนังสือ
- **รูปเรขาคณิต** เส้นตรง สามเหลี่ยม สี่เหลี่ยม และวงกลมถูกจัดให้คม ส่วนกราฟและภาพร่างจะไม่ถูกแตะ
- **ตรงบรรทัด** มีเส้นนำ และดึงตัวที่ลอยขึ้นหรือตกลงกลับมาในบรรทัด
- **ลายมือเดิมไม่หาย** เลือกข้อความแล้วกด *กลับเป็นลายมือเดิม* ได้ทีหลัง

### ลบง่าย

ใช้ปากกาขีดฆ่าไปมาทับสิ่งที่ไม่เอา มันจะหายไปเลยโดยไม่ต้องสลับเครื่องมือ ใช้กับข้อความที่แปลงแล้วได้ด้วย
หรือจะใช้ยางลบ หรือปลายยางลบของปากกาก็ได้

### หน้าที่ไม่มีวันหมด

- **หน้ากระดาษ** เลื่อนเลยหน้าสุดท้ายแล้วเลื่อนต่อ จะได้หน้าใหม่
- **ไม่รู้จบ** หน้าเดียวที่ขยายไปทางขวาและลงล่างเรื่อย ๆ

### โหมดมืดทั้งหน้า

กระดาษและหมึกเปลี่ยนตามด้วย กดรูปพระจันทร์มุมขวาบน ส่วนไฟล์ที่ส่งออกยังเป็นกระดาษขาว

![โหมดมืด](docs/dark.png)

### จัดเก็บและค้นหา

![คลังเอกสาร](docs/library.png)

- โฟลเดอร์ซ้อนกัน แท็บ รายการโปรด ถังขยะ และค้นหาได้ทั้งชื่อ ข้อความ PDF และลายมือ
- นำเข้า PDF แล้วเขียนทับ ส่งออกเป็น PDF ที่ซูมแล้วยังคม

### และอื่น ๆ

ปากกาหมึกซึม ลูกลื่น พู่กัน ดินสอ ไฮไลต์ · บ่วงเลือก ย้าย ย่อขยาย หมุน · รูปภาพและสติกเกอร์ · เทปปิดคำตอบไว้ท่องสอบ ·
อัดเสียงคู่กับเส้นที่เขียน · เลเซอร์และโหมดนำเสนอ · กระดาษ 12 แบบ · ภาษาไทยและอังกฤษ · ไอคอนถาดระบบ · อัปเดตที่ตรวจลายเซ็น

### ข้อจำกัด

- การอ่านลายมือผิดได้ โดยเฉพาะภาษาไทยและลายมือหวัด บรรทัดที่โปรแกรมไม่มั่นใจจะคงเป็นลายมือไว้
- ไม่มีซิงก์คลาวด์ แก้ไขพร้อมกันหลายคน หรือผู้ช่วย AI ออนไลน์ ถ้าจะซิงก์ ให้ตั้งโฟลเดอร์สมุดไว้ใน Syncthing หรือ Dropbox
  และอย่าแก้สมุดเล่มเดียวกันพร้อมกันสองเครื่อง

## เมาส์ปากกา

ใช้ได้กับทุกรุ่นที่ระบบมองเห็น รวมถึง VEIKK โดยไม่จำกัดรายชื่อรุ่น

| ระบบ | อ่านปากกาผ่าน | ต้องทำอะไร |
|---|---|---|
| Linux Wayland | `tablet-v2` | เสียบแล้วใช้ได้ ถ้าเคอร์เนลรู้จักรุ่นนั้น |
| Linux X11 | XInput 2 | เหมือนกัน |
| Windows | Windows Ink | เปิด *Windows Ink* ในโปรแกรมของเมาส์ปากกา |
| macOS | ระบบของ macOS | ติดตั้งไดรเวอร์ของผู้ผลิต และอนุญาตสิทธิ์ที่มันขอ |

*ตั้งค่า → ปากกา* บอกว่าพบอุปกรณ์อะไร ใช้ปรับน้ำหนักมือ และช่วยให้เส้นนิ่งขึ้นได้

## คีย์ลัด

เปลี่ยนได้ทั้งหมดใน *ตั้งค่า → คีย์ลัด* บน macOS ใช้ <kbd>⌘</kbd> แทน <kbd>Ctrl</kbd>

| เครื่องมือ | | คำสั่ง | |
|---|---|---|---|
| `P` | ปากกา | `Ctrl+Z` / `Ctrl+Shift+Z` | เลิกทำ / ทำซ้ำ |
| `N` | ดินสอ | `Ctrl+Shift+B` | สวยอัตโนมัติ เปิด/ปิด |
| `H` | ไฮไลต์ | `Ctrl+Shift+D` | โหมดมืด |
| `E` | ยางลบ | `Ctrl+Shift+C` | แปลงเป็นข้อความ |
| `V` | บ่วงเลือก | `Ctrl+Shift+M` | แปลงเป็นสมการ |
| `S` | รูปทรง | `Ctrl+N` / `Ctrl+T` | สมุดใหม่ / คลังเอกสาร |
| `T` | ข้อความ | `Ctrl+Enter` | เพิ่มหน้า |
| `I` | รูปภาพ | `Ctrl+F` | ค้นหา |
| `K` | สติกเกอร์ | `Ctrl+O` / `Ctrl+E` | นำเข้า / ส่งออก PDF |
| `B` | เทปปิดคำตอบ | `Ctrl+R` | อัดเสียง |
| `L` | เลเซอร์ | `F5` / `F11` | นำเสนอ / เต็มจอ |
| `M` | เลื่อนหน้า | `Ctrl+0` | พอดีหน้าจอ |
| `1`–`6` | สี | `[` / `]` | เส้นบางลง / หนาขึ้น |

## แก้ปัญหา

| อาการ | วิธีแก้ |
|---|---|
| เขียนแล้วไม่ถูกแปลง | ดูว่าดาวน์โหลดตัวอ่านลายมือแล้ว และเปิด *สวยอัตโนมัติ* อยู่ ถ้าครบแล้ว แปลว่าโปรแกรมไม่มั่นใจ ลองเขียนห่างหรือตัวใหญ่ขึ้น |
| แปลงเร็วหรือช้าไป | *ตั้งค่า → ปากกา* ปรับเวลาที่หยุดเขียน |
| ขีดแล้วลบเองโดยไม่ตั้งใจ | ปิด *ขีดฆ่าไปมาหลาย ๆ ที = ลบ* ใน *ตั้งค่า → ปากกา* |
| ปากกาไม่มีน้ำหนักมือ | ดู *ตั้งค่า → ปากกา* ว่าพบอุปกรณ์ไหม บน Windows ให้เปิด Windows Ink |
| พิมพ์ `lekha` แล้วไม่พบคำสั่ง | เปิดจากเมนูแอป หรือเพิ่ม `~/.local/bin` ใน `PATH` |
| Windows SmartScreen เตือน | โปรแกรมยังไม่มีใบรับรองผู้พัฒนาแบบเสียเงิน ตรวจ SHA-256 กับหน้า release ได้ |

ยังไม่หาย [แจ้งปัญหาที่นี่](https://github.com/siraxuth/Lekha/issues) พร้อมบอกระบบและรุ่นเมาส์ปากกา

## ข้อมูลของคุณ

ไม่มีบัญชี ไม่มีการเก็บสถิติ และลายมือไม่ถูกส่งออกจากเครื่อง โปรแกรมต่อเน็ตเฉพาะตอนตรวจอัปเดตและดาวน์โหลดตัวอ่านลายมือ

สมุดอยู่ใน `Documents/Lekha Notes` แต่ละเล่มเป็นโฟลเดอร์ `ชื่อ.lekha/` ที่มี `notebook.json`, ไฟล์ JSON บีบอัดหน้าละไฟล์ และ `assets/`
ไฟล์ `.lekha` ที่ส่งออกคือโฟลเดอร์เดียวกันแบบ zip

## English

Lekha is a pen notebook for Linux, macOS and Windows, written in Rust. Pause for a moment and Thai or English
writing, numbers, formulas and geometric figures become neat; the original ink is kept and one undo brings it back.
Drifting lines are levelled, scratching over ink erases it, pages can be endless, and dark mode covers the paper too.
It also imports and annotates PDFs, searches handwriting, records audio, and keeps everything on your computer.

Install with the commands [above](#ติดตั้ง), then get the readers once under *Settings → Handwriting*.
The interface has an English setting. Recognition makes mistakes, Thai most of all; lines it is unsure of stay as ink.
There is no cloud sync, live collaboration or online AI.

## พัฒนา / Development

```sh
cargo test
LEKHA_HOME=/tmp/lekha cargo run     # separate settings and notes
LEKHA_SCRIPT=steps.txt cargo run    # drive the real window; see src/script.rs
```

[RELEASING.md](RELEASING.md) · [THIRD-PARTY.md](THIRD-PARTY.md)

สัญญาอนุญาต MIT หรือ Apache-2.0 ตามแต่จะเลือก ตัวอ่านสมการ TeXlet เป็นไฟล์แยกที่ดาวน์โหลดภายหลัง ใช้ AGPL-3.0
