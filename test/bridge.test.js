'use strict';

/* Uji jembatan JS (src-tauri/bridge.js) dengan mock window.__TAURI__,
   tanpa perlu menjalankan Tauri. Jalankan: node test/bridge.test.js */

const assert = require('assert');
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const calls = [];
let pendingPaths = ['C:\\Dokumen\\awal.pdf'];
let eventListener = null;

const fakeFiles = {
  'C:\\Dokumen\\awal.pdf': new Uint8Array([37, 80, 68, 70]), // %PDF
  'C:\\Dokumen\\kedua.png': new Uint8Array([137, 80, 78, 71]),
};

const sandbox = {
  console,
  window: {
    __TAURI__: {
      core: {
        invoke: async (cmd, args, options) => {
          calls.push({ cmd, args, options });
          switch (cmd) {
            case 'open_files_dialog':
              return [
                { name: 'awal.pdf', type: 'application/pdf', path: 'C:\\Dokumen\\awal.pdf' },
                { name: 'kedua.png', type: 'image/png', path: 'C:\\Dokumen\\kedua.png' },
              ];
            case 'read_file_bytes': {
              const bytes = fakeFiles[args.path];
              if (!bytes) throw new Error('MISSING: file tidak ada');
              return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
            }
            case 'save_file':
              return { ok: true, canceled: false, name: 'hasil.pdf', path: 'C:\\Dokumen\\hasil.pdf' };
            case 'choose_output_folder':
              return { ok: true, canceled: false, path: 'C:\\Hasil' };
            case 'write_file_to_folder':
              return { ok: true, name: 'batch-2.pdf', path: 'C:\\Hasil\\batch-2.pdf' };
            case 'take_pending_open_files': {
              const paths = pendingPaths;
              pendingPaths = [];
              return paths;
            }
            case 'open_with_status':
              return { ok: true, supported: true, registered: false };
            default:
              return { ok: true };
          }
        },
      },
      event: {
        listen: async (name, handler) => {
          assert.strictEqual(name, 'kodio-pdf:open-files');
          eventListener = handler;
          return () => { eventListener = null; };
        },
      },
    },
  },
};
sandbox.window.window = sandbox.window;

const bridgeSource = fs.readFileSync(
  path.join(__dirname, '..', 'src-tauri', 'bridge.js'), 'utf8');
vm.createContext(sandbox);
vm.runInContext(bridgeSource, sandbox);

(async () => {
  const native = sandbox.window.kodioPdfNative;
  assert.ok(native, 'kodioPdfNative terpasang');
  assert.strictEqual(native.isDesktop, true);
  for (const fn of ['saveFile', 'openFiles', 'readFilePath', 'chooseOutputFolder',
    'writeFileToFolder', 'openWithStatus', 'registerOpenWith',
    'unregisterOpenWith', 'openDefaultAppsSettings', 'onOpenFiles']) {
    assert.strictEqual(typeof native[fn], 'function', fn + ' adalah fungsi');
  }

  // openFiles: dialog -> baca byte tiap file -> item lengkap
  const items = await native.openFiles();
  assert.strictEqual(items.length, 2);
  assert.strictEqual(items[0].name, 'awal.pdf');
  assert.strictEqual(items[0].type, 'application/pdf');
  assert.ok(ArrayBuffer.isView(items[0].bytes));
  assert.deepStrictEqual([...items[0].bytes], [37, 80, 68, 70]);
  assert.strictEqual(items[1].type, 'image/png');

  // readFilePath: file hilang -> { ok:false, missing:true }
  const missing = await native.readFilePath('C:\\Dokumen\\hilang.pdf');
  assert.strictEqual(missing.ok, false);
  assert.strictEqual(missing.missing, true);
  const found = await native.readFilePath('C:\\Dokumen\\kedua.png');
  assert.strictEqual(found.ok, true);
  assert.strictEqual(found.item.name, 'kedua.png');
  assert.strictEqual(found.item.type, 'image/png');

  // saveFile: byte dikirim raw (Uint8Array), metadata lewat header ter-encode
  const saved = await native.saveFile({
    name: 'laporan akhir.pdf',
    bytes: new Uint8Array([1, 2, 3]),
    saveAs: true,
    mime: 'application/pdf',
  });
  assert.strictEqual(saved.ok, true);
  const saveCall = calls.find((c) => c.cmd === 'save_file');
  assert.ok(ArrayBuffer.isView(saveCall.args), 'body save_file raw Uint8Array');
  assert.strictEqual(saveCall.options.headers['x-kodio-name'],
    encodeURIComponent('laporan akhir.pdf'));
  assert.strictEqual(saveCall.options.headers['x-kodio-save-as'], '1');

  // writeFileToFolder: raw + header folder/nama
  const written = await native.writeFileToFolder({
    folder: 'C:\\Hasil Batch',
    name: 'batch.pdf',
    bytes: new Uint8Array([9]),
  });
  assert.strictEqual(written.name, 'batch-2.pdf');
  const writeCall = calls.find((c) => c.cmd === 'write_file_to_folder');
  assert.ok(ArrayBuffer.isView(writeCall.args));
  assert.strictEqual(writeCall.options.headers['x-kodio-folder'],
    encodeURIComponent('C:\\Hasil Batch'));

  // onOpenFiles: antrean awal langsung diteruskan, lalu event berikutnya
  const received = [];
  const unsubscribe = native.onOpenFiles((openItems) => received.push(openItems));
  await new Promise((resolve) => setImmediate(resolve));
  assert.strictEqual(received.length, 1);
  assert.strictEqual(received[0][0].name, 'awal.pdf');

  pendingPaths = ['C:\\Dokumen\\kedua.png'];
  await eventListener();
  assert.strictEqual(received.length, 2);
  assert.strictEqual(received[1][0].name, 'kedua.png');

  unsubscribe();
  await new Promise((resolve) => setImmediate(resolve));
  assert.strictEqual(eventListener, null);

  console.log('Semua uji jembatan JS lulus.');
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
