//! KodioPDF 0.2.0 — bungkus desktop Tauri (Rust) untuk aplikasi satu-file.
//!
//! Semua pemrosesan PDF tetap berjalan lokal di frontend (dist/index.html,
//! tidak diubah dari versi Electron). Rust hanya menyediakan jendela,
//! dialog file asli Windows, dan jembatan native `window.kodioPdfNative`
//! yang bentuknya sama persis dengan preload.js versi Electron.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

/// Jembatan JS yang disuntikkan sebelum index.html berjalan.
const BRIDGE_JS: &str = include_str!("../bridge.js");

/// Batas ukuran file lewat jembatan, sama seperti versi Electron (512 MB).
const MAX_SAVE_BYTES: usize = 512 * 1024 * 1024;

#[derive(Default)]
struct AppState {
    /// Tujuan simpan terakhir per nama file: tombol Simpan menulis ulang ke
    /// file yang sama tanpa dialog; Simpan Sebagai selalu membuka dialog.
    last_save_path_by_name: Mutex<HashMap<String, PathBuf>>,
    /// Alamat file dari argumen CLI / instance kedua yang belum diambil
    /// frontend (misalnya datang sebelum tampilan siap).
    pending_open_files: Mutex<Vec<String>>,
}

/* ============================ Logika murni ============================
   Port dari native-bridge.js versi Electron, supaya perilakunya sama. */

fn extension_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy().to_lowercase()))
        .unwrap_or_default()
}

fn mime_for_name(name: &str) -> &'static str {
    match extension_of(name).as_str() {
        ".pdf" => "application/pdf",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".png" => "image/png",
        ".zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn is_supported_open_file(file_path: &str) -> bool {
    matches!(
        extension_of(file_path).as_str(),
        ".pdf" | ".jpg" | ".jpeg" | ".png"
    )
}

/// Nama file dari frontend tidak boleh mengandung path. Ambil basename saja,
/// buang karakter yang dilarang Windows, dan pastikan ekstensinya masuk akal.
fn sanitize_file_name(name: &str, mime: &str) -> String {
    let normalized = name.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");
    let mut cleaned: String = base
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || (c as u32) < 0x20 {
                '_'
            } else {
                c
            }
        })
        .collect();
    cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        cleaned = "dokumen.pdf".to_string();
    }
    let expected_ext = match mime {
        "application/pdf" => Some(".pdf"),
        "application/zip" => Some(".zip"),
        "image/jpeg" => Some(".jpg"),
        "image/png" => Some(".png"),
        _ => None,
    };
    if let Some(expected) = expected_ext {
        let ext = extension_of(&cleaned);
        if ext != expected && !(expected == ".jpg" && ext == ".jpeg") {
            cleaned.push_str(expected);
        }
    }
    cleaned
}

/// Ambil path file yang didukung dari argv. Argumen pertama adalah exe,
/// flag diawali '-' diabaikan, dan file harus benar-benar ada.
fn parse_open_file_args(argv: &[String]) -> Vec<String> {
    argv.iter()
        .skip(1)
        .filter(|arg| !arg.is_empty() && !arg.starts_with('-'))
        .filter(|arg| is_supported_open_file(arg))
        .filter(|arg| Path::new(arg).exists())
        .cloned()
        .collect()
}

fn save_dialog_filter(name: &str) -> (String, String) {
    let ext = extension_of(name).trim_start_matches('.').to_string();
    let label = match ext.as_str() {
        "pdf" => "Dokumen PDF",
        "zip" => "Arsip ZIP",
        "jpg" | "jpeg" => "Gambar JPG",
        "png" => "Gambar PNG",
        "txt" => "File Teks",
        _ => "File",
    };
    (label.to_string(), ext)
}

/// Nama anti-bentrok di folder tujuan: nama.pdf, nama-2.pdf, nama-3.pdf...
fn unique_file_name_in_folder(folder: &Path, name: &str) -> String {
    if !folder.join(name).exists() {
        return name.to_string();
    }
    let ext = extension_of(name);
    let stem = &name[..name.len() - ext.len()];
    let mut n = 2;
    loop {
        let candidate = format!("{stem}-{n}{ext}");
        if !folder.join(&candidate).exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Header IPC hanya aman untuk ASCII, jadi metadata dari jembatan JS
/// dikirim percent-encoded (encodeURIComponent) dan dibuka di sini.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn header_text(request: &Request<'_>, name: &str) -> String {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(percent_decode)
        .unwrap_or_default()
}

fn raw_body(request: &Request<'_>) -> Result<Vec<u8>, String> {
    match request.body() {
        InvokeBody::Raw(bytes) => {
            if bytes.len() > MAX_SAVE_BYTES {
                Err("File terlalu besar untuk disimpan lewat jembatan native.".to_string())
            } else {
                Ok(bytes.clone())
            }
        }
        InvokeBody::Json(_) => Err("Isi file yang akan disimpan tidak valid.".to_string()),
    }
}

fn open_external(url: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/* ============================ Perintah Tauri ============================ */

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenFileMeta {
    name: String,
    #[serde(rename = "type")]
    mime_type: String,
    path: String,
}

#[tauri::command]
async fn open_files_dialog(app: AppHandle) -> Vec<OpenFileMeta> {
    let picked = app
        .dialog()
        .file()
        .set_title("Buka File")
        .add_filter("PDF dan Gambar", &["pdf", "jpg", "jpeg", "png"])
        .add_filter("Dokumen PDF", &["pdf"])
        .add_filter("Gambar", &["jpg", "jpeg", "png"])
        .add_filter("Semua file", &["*"])
        .blocking_pick_files();

    let Some(files) = picked else {
        return Vec::new();
    };
    files
        .iter()
        .filter_map(|file| file.as_path().map(|path| path.to_path_buf()))
        .map(|path| OpenFileMeta {
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            mime_type: mime_for_name(&path.to_string_lossy()).to_string(),
            path: path.to_string_lossy().into_owned(),
        })
        .collect()
}

/// Baca isi file sebagai respons raw. Error diawali "MISSING:" bila file
/// sudah tidak ada, supaya jembatan JS bisa membedakannya (Dokumen Terakhir).
#[tauri::command]
async fn read_file_bytes(path: String) -> Result<Response, String> {
    if path.trim().is_empty() {
        return Err("Alamat file tidak valid.".to_string());
    }
    if !is_supported_open_file(&path) {
        return Err("Hanya file PDF, JPG, dan PNG yang bisa dibuka.".to_string());
    }
    match std::fs::read(&path) {
        Ok(bytes) => Ok(Response::new(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("MISSING: {err}"))
        }
        Err(err) => Err(err.to_string()),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SaveResult {
    ok: bool,
    canceled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

#[tauri::command]
async fn save_file(
    app: AppHandle,
    state: State<'_, AppState>,
    request: Request<'_>,
) -> Result<SaveResult, String> {
    let mime = {
        let value = header_text(&request, "x-kodio-mime");
        if value.is_empty() {
            "application/pdf".to_string()
        } else {
            value
        }
    };
    let name = sanitize_file_name(&header_text(&request, "x-kodio-name"), &mime);
    let save_as = header_text(&request, "x-kodio-save-as") == "1";
    let bytes = raw_body(&request)?;

    let remembered = if save_as {
        None
    } else {
        state
            .last_save_path_by_name
            .lock()
            .unwrap()
            .get(&name)
            .cloned()
    };

    let target_path = match remembered {
        Some(path) => path,
        None => {
            let (label, ext) = save_dialog_filter(&name);
            let mut dialog = app
                .dialog()
                .file()
                .set_title(if save_as { "Simpan Sebagai" } else { "Simpan File" })
                .set_file_name(&name);
            if !ext.is_empty() {
                dialog = dialog.add_filter(&label, &[ext.as_str()]);
            }
            let picked = dialog.add_filter("Semua file", &["*"]).blocking_save_file();
            let Some(path) = picked.and_then(|file| file.as_path().map(|p| p.to_path_buf()))
            else {
                return Ok(SaveResult {
                    ok: false,
                    canceled: true,
                    name: None,
                    path: None,
                });
            };
            path
        }
    };

    std::fs::write(&target_path, &bytes).map_err(|err| err.to_string())?;
    let saved_name = target_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.clone());
    {
        let mut map = state.last_save_path_by_name.lock().unwrap();
        map.insert(name, target_path.clone());
        map.insert(saved_name.clone(), target_path.clone());
    }
    Ok(SaveResult {
        ok: true,
        canceled: false,
        name: Some(saved_name),
        path: Some(target_path.to_string_lossy().into_owned()),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderResult {
    ok: bool,
    canceled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

#[tauri::command]
async fn choose_output_folder(app: AppHandle) -> FolderResult {
    let picked = app
        .dialog()
        .file()
        .set_title("Pilih Folder Tujuan Hasil Batch")
        .blocking_pick_folder();
    match picked.and_then(|file| file.as_path().map(|p| p.to_path_buf())) {
        Some(path) => FolderResult {
            ok: true,
            canceled: false,
            path: Some(path.to_string_lossy().into_owned()),
        },
        None => FolderResult {
            ok: false,
            canceled: true,
            path: None,
        },
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WriteResult {
    ok: bool,
    name: String,
    path: String,
}

/// Tulis satu hasil batch ke folder pilihan user. create_new memastikan
/// file yang sudah ada tidak pernah ditimpa: bila nama bentrok, coba
/// akhiran angka berikutnya.
#[tauri::command]
async fn write_file_to_folder(request: Request<'_>) -> Result<WriteResult, String> {
    let folder = header_text(&request, "x-kodio-folder");
    let folder_path = PathBuf::from(&folder);
    if folder.trim().is_empty() || !folder_path.is_absolute() {
        return Err("Folder tujuan batch tidak valid.".to_string());
    }
    let raw_name = header_text(&request, "x-kodio-name");
    let raw_ext = extension_of(&raw_name);
    if !raw_ext.is_empty() && raw_ext != ".pdf" {
        return Err("Hasil batch hanya boleh berupa file PDF.".to_string());
    }
    let name = sanitize_file_name(&raw_name, "application/pdf");
    if extension_of(&name) != ".pdf" {
        return Err("Hasil batch hanya boleh berupa file PDF.".to_string());
    }
    let bytes = raw_body(&request)?;

    let mut candidate = unique_file_name_in_folder(&folder_path, &name);
    for _ in 0..1000 {
        let target_path = folder_path.join(&candidate);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target_path)
        {
            Ok(mut file) => {
                file.write_all(&bytes).map_err(|err| err.to_string())?;
                return Ok(WriteResult {
                    ok: true,
                    name: candidate,
                    path: target_path.to_string_lossy().into_owned(),
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                candidate = unique_file_name_in_folder(&folder_path, &name);
            }
            Err(err) => return Err(err.to_string()),
        }
    }
    Err("Terlalu banyak file bernama sama di folder tujuan.".to_string())
}

#[tauri::command]
fn take_pending_open_files(state: State<'_, AppState>) -> Vec<String> {
    let mut pending = state.pending_open_files.lock().unwrap();
    std::mem::take(&mut *pending)
}

/* ================= Pendaftaran "Open with" Windows =================
   Build portable tidak punya installer, jadi Windows belum mengenal
   KodioPDF sebagai aplikasi PDF. Pendaftaran dilakukan per-user saja
   (HKCU, tanpa admin) dan hanya menyentuh entri KodioPDF sendiri;
   asosiasi aplikasi lain tidak diubah. */

const OPEN_WITH_PROG_ID: &str = "KodioPDF.PDF";

fn open_with_unsupported() -> Option<Value> {
    #[cfg(not(windows))]
    {
        return Some(json!({
            "ok": false,
            "supported": false,
            "reason": "Pendaftaran Open With hanya untuk Windows."
        }));
    }
    #[cfg(windows)]
    {
        if cfg!(debug_assertions) {
            return Some(json!({
                "ok": false,
                "supported": false,
                "reason": "Pendaftaran Open With hanya dari KodioPDF.exe hasil paket, bukan mode pengembangan."
            }));
        }
        None
    }
}

#[cfg(windows)]
fn current_exe_path() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let exe = exe.to_string_lossy().into_owned();
    if exe.contains(['"', '\r', '\n', '\0']) {
        return Err("Alamat KodioPDF.exe mengandung karakter tidak valid.".to_string());
    }
    if !Path::new(&exe).is_absolute() || extension_of(&exe) != ".exe" {
        return Err(
            "Alamat KodioPDF.exe harus alamat Windows mutlak berakhiran .exe.".to_string(),
        );
    }
    Ok(exe)
}

#[cfg(windows)]
mod registry {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    pub fn set_value(key_path: &str, value_name: &str, data: &str) -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu
            .create_subkey(key_path)
            .map_err(|err| err.to_string())?;
        key.set_value(value_name, &data)
            .map_err(|err| err.to_string())
    }

    pub fn get_value(key_path: &str, value_name: &str) -> Option<String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu.open_subkey(key_path).ok()?;
        key.get_value::<String, _>(value_name).ok()
    }

    pub fn delete_key(key_path: &str) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(key_path);
    }

    pub fn delete_value(key_path: &str, value_name: &str) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey_with_flags(key_path, winreg::enums::KEY_SET_VALUE) {
            let _ = key.delete_value(value_name);
        }
    }
}

#[cfg(windows)]
fn exe_path_from_open_command(command: &str) -> Option<String> {
    let trimmed = command.trim_start();
    let rest = trimmed.strip_prefix('"')?;
    let end = rest.find('"')?;
    let exe = &rest[..end];
    if exe.to_lowercase().ends_with(".exe") {
        Some(exe.to_string())
    } else {
        None
    }
}

fn open_with_status_value() -> Value {
    if let Some(unsupported) = open_with_unsupported() {
        return unsupported;
    }
    #[cfg(windows)]
    {
        let current_exe = current_exe_path().unwrap_or_default();
        let command = registry::get_value(
            "Software\\Classes\\KodioPDF.PDF\\shell\\open\\command",
            "",
        );
        let registered_app =
            registry::get_value("Software\\RegisteredApplications", "KodioPDF");
        let prog_id_listed = registry::get_value(
            "Software\\Classes\\.pdf\\OpenWithProgids",
            OPEN_WITH_PROG_ID,
        )
        .is_some();
        let registered_exe = command
            .as_deref()
            .and_then(exe_path_from_open_command);
        let registered = registered_exe.is_some();
        let up_to_date = registered
            && registered_exe
                .as_deref()
                .map(|exe| exe.to_lowercase() == current_exe.to_lowercase())
                .unwrap_or(false);
        return json!({
            "ok": true,
            "supported": true,
            "registered": registered,
            "upToDate": up_to_date,
            "registeredExePath": registered_exe,
            "currentExePath": if current_exe.is_empty() { Value::Null } else { json!(current_exe) },
            "inRegisteredApplications": registered_app.as_deref() == Some("Software\\KodioPDF\\Capabilities"),
            "inOpenWithProgIds": prog_id_listed
        });
    }
    #[cfg(not(windows))]
    {
        json!({ "ok": false, "supported": false })
    }
}

#[tauri::command]
fn open_with_status() -> Value {
    open_with_status_value()
}

#[tauri::command]
fn register_open_with() -> Result<Value, String> {
    if let Some(unsupported) = open_with_unsupported() {
        return Ok(unsupported);
    }
    #[cfg(windows)]
    {
        let exe = current_exe_path()?;
        let command = format!("\"{exe}\" \"%1\"");
        let icon = format!("\"{exe}\",0");
        // (kunci, nama nilai, isi) — "" berarti nilai bawaan (Default).
        let entries: [(&str, &str, &str); 14] = [
            ("Software\\Classes\\KodioPDF.PDF", "", "Dokumen PDF KodioPDF"),
            (
                "Software\\Classes\\KodioPDF.PDF",
                "FriendlyTypeName",
                "Dokumen PDF KodioPDF",
            ),
            ("Software\\Classes\\KodioPDF.PDF\\DefaultIcon", "", &icon),
            (
                "Software\\Classes\\KodioPDF.PDF\\shell\\open\\command",
                "",
                &command,
            ),
            (
                "Software\\Classes\\.pdf\\OpenWithProgids",
                OPEN_WITH_PROG_ID,
                "",
            ),
            (
                "Software\\Classes\\Applications\\KodioPDF.exe",
                "FriendlyAppName",
                "KodioPDF",
            ),
            (
                "Software\\Classes\\Applications\\KodioPDF.exe\\DefaultIcon",
                "",
                &icon,
            ),
            (
                "Software\\Classes\\Applications\\KodioPDF.exe\\SupportedTypes",
                ".pdf",
                "",
            ),
            (
                "Software\\Classes\\Applications\\KodioPDF.exe\\shell\\open\\command",
                "",
                &command,
            ),
            ("Software\\KodioPDF\\Capabilities", "ApplicationName", "KodioPDF"),
            (
                "Software\\KodioPDF\\Capabilities",
                "ApplicationDescription",
                "KodioPDF — membuka, menggabungkan, mengompres, menganotasi, dan melindungi PDF secara offline.",
            ),
            (
                "Software\\KodioPDF\\Capabilities",
                "ApplicationIcon",
                &icon,
            ),
            (
                "Software\\KodioPDF\\Capabilities\\FileAssociations",
                ".pdf",
                OPEN_WITH_PROG_ID,
            ),
            (
                "Software\\RegisteredApplications",
                "KodioPDF",
                "Software\\KodioPDF\\Capabilities",
            ),
        ];
        for (key, name, data) in entries {
            registry::set_value(key, name, data)?;
        }
    }
    Ok(open_with_status_value())
}

#[tauri::command]
fn unregister_open_with() -> Value {
    if let Some(unsupported) = open_with_unsupported() {
        return unsupported;
    }
    #[cfg(windows)]
    {
        // Hanya entri KodioPDF yang dihapus; yang memang sudah tidak ada
        // bukan kegagalan.
        registry::delete_key("Software\\Classes\\KodioPDF.PDF");
        registry::delete_key("Software\\Classes\\Applications\\KodioPDF.exe");
        registry::delete_key("Software\\KodioPDF");
        registry::delete_value("Software\\Classes\\.pdf\\OpenWithProgids", OPEN_WITH_PROG_ID);
        registry::delete_value("Software\\RegisteredApplications", "KodioPDF");
    }
    open_with_status_value()
}

/// Windows tidak mengizinkan aplikasi menjadikan dirinya default diam-diam;
/// tombol ini hanya membuka Settings agar user memilih sendiri.
#[tauri::command]
fn open_default_apps_settings() -> Value {
    #[cfg(windows)]
    {
        open_external("ms-settings:defaultapps");
        json!({ "ok": true })
    }
    #[cfg(not(windows))]
    {
        json!({
            "ok": false,
            "reason": "Pengaturan aplikasi bawaan hanya untuk Windows."
        })
    }
}

/* ============================ Titik masuk ============================ */

pub fn run() {
    let argv: Vec<String> = std::env::args().collect();
    let initial_files = parse_open_file_args(&argv);

    tauri::Builder::default()
        // Single-instance harus jadi plugin pertama: membuka PDF kedua dari
        // Explorer meneruskan file-nya ke jendela yang sudah berjalan.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let files = parse_open_file_args(&argv);
            if !files.is_empty() {
                if let Some(state) = app.try_state::<AppState>() {
                    state.pending_open_files.lock().unwrap().extend(files);
                }
                let _ = app.emit("kodio-pdf:open-files", ());
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            last_save_path_by_name: Mutex::new(HashMap::new()),
            pending_open_files: Mutex::new(initial_files),
        })
        .invoke_handler(tauri::generate_handler![
            open_files_dialog,
            read_file_bytes,
            save_file,
            choose_output_folder,
            write_file_to_folder,
            take_pending_open_files,
            open_with_status,
            register_open_with,
            unregister_open_with,
            open_default_apps_settings
        ])
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("KodioPDF")
                .inner_size(1280.0, 800.0)
                .min_inner_size(900.0, 600.0)
                .background_color(tauri::window::Color(11, 18, 32, 255))
                .initialization_script(BRIDGE_JS)
                // Seret file dari Explorer harus sampai ke HTML5 drop di
                // index.html, bukan ditangkap handler bawaan Tauri.
                // window.open dari frontend (mis. cadangan cetak blob:)
                // diizinkan untuk alamat internal; tautan web eksternal
                // dibuka di browser dan tidak jadi jendela aplikasi.
                .on_new_window(|url, _features| {
                    let host = url.host_str().unwrap_or("");
                    if host == "tauri.localhost" || host == "asset.localhost" {
                        return tauri::webview::NewWindowResponse::Allow;
                    }
                    match url.scheme() {
                        "blob" | "data" | "about" => {
                            tauri::webview::NewWindowResponse::Allow
                        }
                        "http" | "https" => {
                            open_external(url.as_str());
                            tauri::webview::NewWindowResponse::Deny
                        }
                        _ => tauri::webview::NewWindowResponse::Deny,
                    }
                })
                .disable_drag_drop_handler()
                // Tautan eksternal dibuka di browser, bukan di dalam aplikasi.
                .on_navigation(|url| {
                    // Di Windows, Tauri menyajikan frontend dari
                    // http://tauri.localhost — itu halaman aplikasi sendiri,
                    // bukan tautan eksternal, jadi harus diizinkan.
                    // (Tanpa pengecualian ini jendela tampil hitam kosong
                    // dan halaman aplikasi malah dibuka di browser.)
                    let host = url.host_str().unwrap_or("");
                    if host == "tauri.localhost" || host == "asset.localhost" {
                        return true;
                    }
                    let scheme = url.scheme();
                    if scheme == "http" || scheme == "https" {
                        open_external(url.as_str());
                        return false;
                    }
                    true
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("KodioPDF gagal dijalankan");
}
