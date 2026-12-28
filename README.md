# KodioPDF 0.2.0 — versi Tauri (Rust)

KodioPDF adalah aplikasi desktop PDF **100% offline** untuk Windows:
membuka, menggabungkan, mengompres, mengatur halaman, menganotasi, OCR,
formulir, dan melindungi PDF tanpa mengunggah dokumen ke server mana pun.

Versi 0.2.0 memakai **Tauri + Rust** menggantikan Electron (0.1.0).
Tampilannya sama, yang diganti bungkus dan mesin belakangnya, sehingga
ukurannya turun dari paket Electron 158 MB menjadi exe portable ±14 MB
dan installer ±10 MB.

**Unduh:** halaman rilis GitHub repo ini, atau https://kodio.my.id/kodiopdf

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

- `dist/index.html` adalah tampilan satu-file KodioPDF. Semua logika
  PDF tetap di situ; versi 0.2.0 menyesuaikan jalur cetaknya untuk
  WebView2 (dialog cetak mencetak halaman dokumen, termasuk Ctrl+P).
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
| Ukuran paket | ZIP 158 MB | exe portable ±14 MB, installer ±10 MB |
| Tampilan & fitur | — | sama persis, file index.html yang sama |
| Dialog file | dialog Windows via Electron | dialog Windows via plugin Tauri |
| Open With | `reg.exe` | registry langsung (winreg) |


## Batasan

- Exe portable mengandalkan WebView2 yang sudah ada di Windows
  (umumnya ada di Windows 10/11). Installer membawa bootstrapper-nya.
- Aplikasi belum ditandatangani digital, jadi SmartScreen Windows bisa
  menampilkan peringatan saat pertama dijalankan (More info → Run anyway).
- CSP dimatikan (`"csp": null`) supaya index.html satu-file berperilaku
  persis seperti sebelumnya. Ini aman untuk aplikasi offline lokal,
  tapi bisa diketatkan di tahap berikutnya.
- Izin frontend seminimal mungkin (`core:default`); dialog dan akses
  disk hanya lewat perintah Rust sendiri, bukan dari tampilan.
- Teruji di Windows oleh pembuatnya (28 Desember 2026): tampilan,
  Open with, simpan, drag-drop, batch, dan cetak termasuk Ctrl+P.
