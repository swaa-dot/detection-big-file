const fs = require('node:fs/promises');
const path = require('node:path');
const os = require('node:os');

const hasil = [];

async function pindai(folder) {
    let isi;
    try {
        isi = await fs.readdir(folder, { withFileTypes: true });
    } catch {
        return; // folder tanpa izin
    }

    for (const item of isi) {
        const lokasi = path.join(folder, item.name);
        if (item.isDirectory()) {
            await pindai(lokasi);
        } else if (item.isFile()) {
            try {
                const { size } = await fs.stat(lokasi);
                hasil.push({ size, lokasi });
            } catch {
                // file terkunci
            }
        }
    }
}

(async () => {
    await pindai(process.argv[2] || os.homedir());
    hasil.sort((a, b) => b.size - a.size);
    for (const f of hasil.slice(0, 20)) {
        console.log(`${(f.size / 1024 ** 2).toFixed(1).padStart(10)} MB  ${f.lokasi}`);
    }
})();