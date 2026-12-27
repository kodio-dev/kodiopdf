'use strict';

/* Jembatan native KodioPDF versi Tauri.
   Disuntikkan Rust lewat initialization_script sebelum index.html jalan,
   jadi index.html tidak perlu diubah sama sekali. Bentuk window.kodioPdfNative
   di sini sama persis dengan preload.js versi Electron.

   Isi file besar dikirim sebagai body raw IPC (Uint8Array / ArrayBuffer),
   bukan array JSON, supaya PDF belasan MB tidak membengkak di perjalanan. */

(function () {
  function invoke(cmd, args, options) {
    return window.__TAURI__.core.invoke(cmd, args, options);
  }

  function mimeForName(name) {
    var ext = String(name || '').toLowerCase().match(/\.[^.]+$/);
    ext = ext ? ext[0] : '';
    return {
      '.pdf': 'application/pdf',
      '.jpg': 'image/jpeg',
      '.jpeg': 'image/jpeg',
      '.png': 'image/png',
      '.zip': 'application/zip'
    }[ext] || 'application/octet-stream';
  }

  function baseName(filePath) {
    return String(filePath || '').split(/[\\/]/).pop();
  }

  function toUint8(bytes) {
    if (bytes instanceof Uint8Array) return bytes;
    if (bytes instanceof ArrayBuffer) return new Uint8Array(bytes);
    return new Uint8Array(bytes);
  }

  /* Baca byte satu file dari Rust (respons raw), lalu bungkus jadi item
     { name, type, path, bytes } seperti yang diharapkan index.html. */
  async function readItem(filePath, meta) {
    var buffer = await invoke('read_file_bytes', { path: filePath });
    return {
      name: (meta && meta.name) || baseName(filePath),
      type: (meta && meta.type) || mimeForName(filePath),
      path: filePath,
      bytes: toUint8(buffer)
    };
  }

  async function readItems(paths) {
    var items = [];
    for (var i = 0; i < paths.length; i++) {
      items.push(await readItem(paths[i]));
    }
    return items;
  }

  window.kodioPdfNative = {
    isDesktop: true,

    /* payload: { name, bytes: Uint8Array, saveAs, mime }
       hasil:   { ok, canceled, name, path } */
    saveFile: function (payload) {
      return invoke('save_file', toUint8(payload.bytes), {
        headers: {
          'x-kodio-name': encodeURIComponent(payload.name || 'dokumen.pdf'),
          'x-kodio-mime': payload.mime || 'application/pdf',
          'x-kodio-save-as': payload.saveAs === true ? '1' : '0'
        }
      });
    },

    /* hasil: [{ name, type, path, bytes: Uint8Array }] — kosong bila dibatalkan */
    openFiles: async function () {
      var metas = await invoke('open_files_dialog');
      var items = [];
      for (var i = 0; i < metas.length; i++) {
        items.push(await readItem(metas[i].path, metas[i]));
      }
      return items;
    },

    /* Dokumen Terakhir: baca ulang file dari alamatnya (PDF/JPG/PNG saja).
       hasil: { ok, item } atau { ok:false, missing:true } */
    readFilePath: async function (filePath) {
      try {
        return { ok: true, item: await readItem(filePath) };
      } catch (err) {
        if (String(err && err.message ? err.message : err).indexOf('MISSING:') === 0) {
          return { ok: false, missing: true };
        }
        throw err;
      }
    },

    /* Proses Batch desktop: pilih folder tujuan hasil.
       hasil: { ok, canceled, path } */
    chooseOutputFolder: function () {
      return invoke('choose_output_folder');
    },

    /* payload: { folder, name, bytes: Uint8Array }
       hasil:   { ok, name, path } — tidak pernah menimpa file yang ada. */
    writeFileToFolder: function (payload) {
      return invoke('write_file_to_folder', toUint8(payload.bytes), {
        headers: {
          'x-kodio-folder': encodeURIComponent(payload.folder || ''),
          'x-kodio-name': encodeURIComponent(payload.name || 'dokumen.pdf')
        }
      });
    },

    /* Pendaftaran "Open with" Windows (HKCU, tanpa admin). */
    openWithStatus: function () { return invoke('open_with_status'); },
    registerOpenWith: function () { return invoke('register_open_with'); },
    unregisterOpenWith: function () { return invoke('unregister_open_with'); },
    openDefaultAppsSettings: function () { return invoke('open_default_apps_settings'); },

    /* File dari argumen baris perintah / instance kedua. Rust mengantrekan
       alamat file; di sini antrean diambil, dibaca isinya, lalu diteruskan
       ke callback sebagai item lengkap. */
    onOpenFiles: function (callback) {
      var unlistenPromise = null;
      var draining = false;
      var drainAgain = false;

      async function drain() {
        if (draining) { drainAgain = true; return; }
        draining = true;
        try {
          do {
            drainAgain = false;
            var paths = await invoke('take_pending_open_files');
            if (paths && paths.length) {
              var items = await readItems(paths);
              if (items.length) callback(items);
            }
          } while (drainAgain);
        } catch (err) {
          if (window.console) console.error('KodioPDF: gagal membuka file dari argumen', err);
        } finally {
          draining = false;
        }
      }

      if (window.__TAURI__ && window.__TAURI__.event) {
        unlistenPromise = window.__TAURI__.event.listen('kodio-pdf:open-files', drain);
      }
      /* Ambil file yang sudah mengantre sebelum frontend siap. */
      drain();

      return function () {
        if (unlistenPromise) {
          unlistenPromise.then(function (unlisten) { unlisten(); });
        }
      };
    }
  };
})();
