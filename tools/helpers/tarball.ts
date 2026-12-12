export type EntryType = "file" | "dir" | "symlink" | "hardlink" | "other";

/** A file, directory, or link in a tarball. */
export interface Entry {
    path: string;
    type: EntryType;
    mode: number;
    mtime: number;
    data: Buffer;
    linkPath: string;
}

const BLOCK_SIZE = 512;

/** A field in a tar header. */
interface Field {
    offset: number;
    len: number;
}

/** POSIX ustar layout. */
const HEADER = {
    name: { offset: 0, len: 100 },
    mode: { offset: 100, len: 8 },
    size: { offset: 124, len: 12 },
    mtime: { offset: 136, len: 12 },
    typeflag: { offset: 156, len: 1 },
    linkname: { offset: 157, len: 100 },
    magic: { offset: 257, len: 6 },
    prefix: { offset: 345, len: 155 },
} satisfies Record<string, Field>;

const USTAR_MAGIC = "ustar";

/** Type flags. */
const TypeFlag = {
    FILE: "0",
    HARDLINK: "1",
    SYMLINK: "2",
    DIR: "5",
    CONTIGUOUS: "7",
    PAX_EXTENDED: "x",
    PAX_GLOBAL: "g",
    GNU_LONG_NAME: "L",
    GNU_LONG_LINK: "K",
} as const;

const TYPE_BY_FLAG = new Map<string, EntryType>([
    [TypeFlag.FILE, "file"],
    [TypeFlag.CONTIGUOUS, "file"],
    [TypeFlag.HARDLINK, "hardlink"],
    [TypeFlag.SYMLINK, "symlink"],
    [TypeFlag.DIR, "dir"],
]);

function asBuffer(bytes: Uint8Array): Buffer {
    return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

const ZSTD_MAGIC = 0xfd2fb528;
const GZIP_MAGIC = 0x1f8b;

/** Decompresses gzip or zstd data. */
function decompress(bytes: Uint8Array<ArrayBuffer>): Buffer {
    const buf = asBuffer(bytes);

    if (buf.length >= 4 && buf.readUInt32LE(0) === ZSTD_MAGIC) {
        return asBuffer(Bun.zstdDecompressSync(bytes));
    }

    if (buf.length >= 2 && buf.readUInt16BE(0) === GZIP_MAGIC) {
        return asBuffer(Bun.gunzipSync(bytes));
    }

    // Not compressed.
    return buf;
}

/** Reads a NUL-terminated string from `buf[offset..offset+len]`. */
function readCString(buf: Buffer, offset = 0, len = buf.length): string {
    const field = buf.toString("latin1", offset, offset + len);
    return field.split("\0")[0];
}

/** Reads a NUL-terminated string header field. */
function readField(header: Buffer, field: Field): string {
    return readCString(header, field.offset, field.len);
}

function readOctalField(header: Buffer, field: Field): number {
    const text = readField(header, field).trim();
    if (text === "") {
        return 0;
    }

    return parseInt(text, 8);
}

function parsePaxRecords(data: Buffer): Map<string, string> {
    const records = new Map<string, string>();
    const text = data.toString("latin1");

    let i = 0;
    while (i < text.length) {
        // Parse "<len> <key>=<value>\n".
        const len = parseInt(text.slice(i));
        const record = text.slice(text.indexOf(" ", i) + 1, i + len - 1);
        const eqIndex = record.indexOf("=");
        records.set(record.slice(0, eqIndex), record.slice(eqIndex + 1));
        i += len;
    }

    return records;
}

function readPath(header: Buffer): string {
    const name = readField(header, HEADER.name);
    if (readField(header, HEADER.magic) !== USTAR_MAGIC) {
        return name;
    }

    // Prepend the ustar prefix if it's present.
    const prefix = readField(header, HEADER.prefix);
    if (prefix === "") {
        return name;
    }

    return `${prefix}/${name}`;
}

/** Parses a (possibly compressed) tarball into a list of entries. */
export function readTarball(tarballBytes: Uint8Array<ArrayBuffer>): Entry[] {
    const tar = decompress(tarballBytes);
    const entries: Entry[] = [];
    let overrides = new Map<string, string>();
    let offset = 0;
    while (offset + BLOCK_SIZE <= tar.length) {
        const header = tar.subarray(offset, offset + BLOCK_SIZE);

        const endOfArchive = header.every(byte => byte === 0);
        if (endOfArchive) {
            break;
        }

        const size = readOctalField(header, HEADER.size);
        const data = tar.subarray(offset + BLOCK_SIZE, offset + BLOCK_SIZE + size);
        const flag = readField(header, HEADER.typeflag) || TypeFlag.FILE;
        offset += BLOCK_SIZE + Math.ceil(size / BLOCK_SIZE) * BLOCK_SIZE;

        if (flag === TypeFlag.PAX_EXTENDED) {
            overrides = parsePaxRecords(data);
            continue;
        }

        if (flag === TypeFlag.GNU_LONG_NAME) {
            overrides.set("path", readCString(data));
            continue;
        }

        if (flag === TypeFlag.GNU_LONG_LINK) {
            overrides.set("linkpath", readCString(data));
            continue;
        }

        if (flag === TypeFlag.PAX_GLOBAL) {
            continue;
        }

        entries.push({
            path: overrides.get("path") ?? readPath(header),
            type: TYPE_BY_FLAG.get(flag) ?? "other",
            mode: readOctalField(header, HEADER.mode) & 0o7777,
            mtime: readOctalField(header, HEADER.mtime),
            data,
            linkPath: overrides.get("linkpath") ?? readField(header, HEADER.linkname),
        });

        // Clear the overrides for the next entry.
        overrides = new Map();
    }

    return entries;
}
