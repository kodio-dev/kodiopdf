# KodioPDF 0.2.0 — versi Tauri (tahap 1)

Ini bungkus desktop baru untuk KodioPDF, memakai **Tauri + Rust** menggantikan
Electron. Tampilannya **sama persis** seperti yang sudah dipakai sekarang —
yang diganti cuma bungkus dan mesin belakangnya, supaya ukurannya jauh lebih
ringan dari paket Electron yang 158 MB.

## Cara kerjanya

```
┌─────────────────────────────────────────────────────────┐
│ Tampilan KodioPDF (dist/index.html, tidak diubah)       │
│ ribbon navy, tab dokumen, viewer, gabung, kompres,      │
│ anotasi, proteksi, OCR, formulir, batch                 │
│ ditampilkan WebView2 bawaan Windows                     │
└──────────────────────┬──────────────────────────────────┘
                       │ window.kodioPdfNative
                       │ (jembatan disuntikkan Rust)
┌──────────────────────▼──────────────────────────────────┐
│ Mesin belakang Rust (src-tauri/src/lib.rs)              │
│ jendela, dialog buka/simpan, baca-tulis file,           │
│ dokumen terakhir, Open With Windows, single-instance    │
└──────────────────────┬──────────────────────────────────┘
                       │
                 Windows + file PDF pengguna (100% offline)
```

- `dist/index.html` adalah salinan persis dari versi Electron
  (hash SHA-256-nya sama). Semua logika PDF tetap di situ.
- `src-tauri/bridge.js` disuntikkan Rust lewat `initialization_script`
  sebelum halaman jalan. Isinya membuat `window.kodioPdfNative` dengan
  bentuk yang sama persis seperti `preload.js` versi Electron, jadi
  index.html tidak sadar bungkusnya sudah ganti.
- Isi file besar dikirim sebagai body raw IPC (bukan array JSON), jadi
  PDF belasan MB tidak membengkak di perjalanan antara tampilan dan Rust.
- Seret file dari Explorer tetap sampai ke area drop di tampilan
  (handler drag-drop bawaan Tauri dimatikan dengan sengaja).
- Membuka PDF kedua dari Explorer meneruskan file-nya ke jendela yang
  sudah berjalan (single-instance), termasuk file dari argumen pertama
  saat aplikasi baru dibuka.
- Pendaftaran "Open with" Windows sama seperti versi Electron: per-user
  (HKCU, tanpa admin), hanya entri KodioPDF sendiri yang disentuh.
  Bedanya, sekarang ditulis langsung lewat crate `winreg`, bukan `reg.exe`.
- Installer NSIS dipasang per-user (tanpa admin) dan mendaftarkan
  asosiasi file `.pdf`. WebView2 memakai bootstrapper tertanam supaya
  installer tetap bisa jalan di komputer kantor yang offline
  (menambah ±2 MB ke installer).

## Struktur folder

```
kodiopdf-tauri/
├── dist/index.html              tampilan KodioPDF (salinan identik)
├── src-tauri/
│   ├── Cargo.toml               dependensi Rust, versi 0.2.0
│   ├── tauri.conf.json          konfigurasi Tauri + bundle NSIS
│   ├── bridge.js                jembatan window.kodioPdfNative
│   ├── capabilities/default.json  izin frontend (minimal: core:default)
│   ├── icons/                   ikon KodioPDF
│   └── src/
│       ├── main.rs              titik masuk
│       └── lib.rs               semua perintah native Rust
├── test/bridge.test.js          uji jembatan JS dengan mock Tauri
└── .github/workflows/build-windows.yml
```

## Cara build

### Pilihan A — GitHub Actions (tanpa pasang apa-apa di komputer)

1. Salin **isi** folder ini ke root repo `kodio-dev/kodiopdf`
   (workflow mengasumsikan `src-tauri/` dan `dist/` ada di root repo).
2. Push ke branch `main`, atau buka tab **Actions** lalu jalankan
   workflow **Build KodioPDF Windows** secara manual.
3. Setelah selesai, unduh artifact-nya:
   - `KodioPDF-portable-windows` — `KodioPDF.exe` portable, tinggal jalan.
   - `KodioPDF-installer-windows` — installer NSIS per-user.

### Pilihan B — build lokal di Windows

Syarat: Rust stable (rustup), Microsoft C++ Build Tools, dan WebView2
(sudah bawaan Windows 10/11).

```powershell
cargo install tauri-cli --version "^2" --locked
cargo tauri build --no-bundle     # exe portable di src-tauri/target/release/KodioPDF.exe
cargo tauri build --bundles nsis  # installer di src-tauri/target/release/bundle/nsis/
cargo tauri dev                   # mode pengembangan (jendela langsung terbuka)
```

Catatan: di mode pengembangan (`cargo tauri dev`), pendaftaran Open With
sengaja tidak aktif — sama seperti versi Electron, pendaftaran hanya dari
exe hasil paket.

## Perbedaan dengan versi Electron

| Hal | Electron (0.1.0) | Tauri (0.2.0) |
|---|---|---|
| Mesin tampilan | Chromium dibawa aplikasi | WebView2 bawaan Windows |
| Mesin belakang | Node.js | Rust (program native) |
| Ukuran paket | ZIP 158 MB | exe portable diperkirakan belasan–20-an MB* |
| Tampilan & fitur | — | sama persis, file index.html yang sama |
| Dialog file | dialog Windows via Electron | dialog Windows via plugin Tauri |
| Open With | `reg.exe` | registry langsung (winreg) |

\* Perkiraan: index.html 12 MB terkompresi di dalam exe ditambah program
Rust-nya. Angka pastinya baru ketahuan setelah build Windows pertama.

## Batasan dan yang belum teruji

Jujur saja, tahap 1 ini **belum pernah dijalankan di Windows**. Yang sudah
diverifikasi dari Linux (27–28 Desember 2026):

- `dist/index.html` identik byte-per-byte dengan aslinya
  (SHA-256 `404318ab…f655f2c71` untuk keduanya).
- `cargo check --target x86_64-pc-windows-msvc` lulus, profil debug
  maupun release — seluruh kode Rust termasuk registry Windows,
  dialog, dan single-instance lolos pemeriksaan tipe untuk target
  Windows. (Perlu `llvm-rc` di PATH; di VM Linux ada di
  `/usr/lib/llvm-23/bin`.)
- `node test/bridge.test.js` lulus.
- Konfigurasi JSON/TOML/YAML valid.

Sisanya menunggu uji pertama di Windows, terutama:

- **Jendela Cetak** (tombol Cetak membuka PDF hasil di jendela baru lewat
  `blob:`). Di Electron ini ditangani khusus; di WebView2 perilakunya
  belum diketahui. Kalau tidak jalan, perlu penanganan khusus di Rust.
- **Unduhan blob** yang lolos dari jalur simpan native. Di Electron ada
  dialog simpan cadangan; di Tauri belum ada padanannya.
- Perbedaan WebView2 vs Brave/Chromium: drag-drop, kecepatan viewer,
  OCR, dan cetak perlu dicoba satu-satu.
- Exe portable mengandalkan WebView2 yang sudah ada di Windows
  (umumnya ada di Windows 10/11). Installer membawa bootstrapper-nya.
- CSP dimatikan (`"csp": null`) supaya index.html satu-file berperilaku
  persis seperti sebelumnya. Ini aman untuk aplikasi offline lokal,
  tapi bisa diketatkan di tahap berikutnya.
- Izin frontend seminimal mungkin (`core:default`); dialog dan akses
  disk hanya lewat perintah Rust sendiri, bukan dari tampilan.

## Uji jembatan JS

```bash
node test/bridge.test.js
```

Menguji `bridge.js` dengan mock `window.__TAURI__`: bentuk kontrak,
transfer byte raw, file hilang di Dokumen Terakhir, dan antrean file
dari argumen/instance kedua.
