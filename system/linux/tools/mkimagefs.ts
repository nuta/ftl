import * as fs from "node:fs";
import { parseArgs } from "node:util";
import { FsTree, type FsObject } from "./helpers/fs-tree";

const MAGIC = "IMAGEFS\0";
const VERSION = 1;
const ROOT_INO = 0;
const MIN_PAGE_SIZE = 4096;
const FS_HEADER_SIZE = 40;
const INODE_SIZE = 32;
const DIRENT_SIZE = 128;
const NAME_MAX = 120;

function alignUp(value: number, align: number): number {
    return Math.ceil(value / align) * align;
}

class Inode {
    nlink: number;
    size: number;
    data: Buffer;
    imageOffset = 0;

    constructor(
        readonly ino: number,
        readonly obj: FsObject,
    ) {
        this.nlink = obj.isDir() ? 2 : 0;
        this.size = obj.data.length;
        this.data = obj.data;
    }
}

/** Encodes a directory entry. */
function encodeDirent(name: string, inode: Inode): Buffer {
    const buf = Buffer.alloc(DIRENT_SIZE);

    // The inode number.
    buf.writeUInt32LE(inode.ino, 0);
    // The name length.
    buf.writeUInt8(name.length, 4);
    // The file type. Same as Linux's d_type.
    buf.writeUInt8(inode.obj.type >> 12, 5);
    // The name. We don't need to add a padding after the name because
    // Buffer.alloc already zeroed the buffer.
    buf.write(name, 8, "ascii");
    return buf;
}

function collectInodes(root: FsObject): Inode[] {
    const inodes = new Map<FsObject, Inode>([[root, new Inode(ROOT_INO, root)]]);
    for (const dir of inodes.values()) {
        if (!dir.obj.isDir()) {
            continue;
        }

        // Sort children by name. This is mandatory for imagefs to allow binary
        // search.
        const children = [...dir.obj.children].sort(([a], [b]) => (a < b ? -1 : 1));

        const dirents: Buffer[] = [];
        for (const [name, obj] of children) {
            if (name.length > NAME_MAX) {
                console.warn(`mkimagefs: skipping too long name ${name}`);
                continue;
            }

            let child = inodes.get(obj);
            if (!child) {
                // Create a new inode for the child.
                child = new Inode(inodes.size /* inode number */, obj);
                inodes.set(obj, child);
            }

            if (obj.isDir()) {
                dir.nlink++;
            } else {
                child.nlink++;
            }

            dirents.push(encodeDirent(name, child));
        }

        // Save the directory contents.
        dir.data = Buffer.concat(dirents);
        dir.size = dirents.length;
    }

    return [...inodes.values()];
}

/** Encodes the filesystem header. */
function encodeHeader(numInodes: number, inodeTableOff: number, imageSize: number): Buffer {
    const buf = Buffer.alloc(FS_HEADER_SIZE);
    buf.write(MAGIC, 0, "latin1");
    buf.writeUInt32LE(VERSION, 8);
    buf.writeUInt32LE(numInodes, 12);
    buf.writeUInt32LE(ROOT_INO, 16);
    buf.writeBigUInt64LE(BigInt(inodeTableOff), 24);
    buf.writeBigUInt64LE(BigInt(imageSize), 32);
    return buf;
}

/** Encodes an inode. */
function encodeInode(inode: Inode): Buffer {
    const buf = Buffer.alloc(INODE_SIZE);
    buf.writeUInt32LE(inode.obj.mode, 0);
    buf.writeUInt32LE(inode.nlink, 4);
    buf.writeBigUInt64LE(BigInt(inode.size), 8);
    buf.writeBigUInt64LE(BigInt(inode.imageOffset), 16);
    buf.writeBigInt64LE(BigInt(inode.obj.mtime), 24);
    return buf;
}

/** Assigns data offsets to the inodes, and returns the image size. */
function placeData(inodes: Inode[], start: number): number {
    let end = start;
    for (const inode of inodes) {
        const isFile = inode.obj.isFile();
        inode.imageOffset = isFile ? alignUp(end, MIN_PAGE_SIZE) : end;
        end = inode.imageOffset + inode.data.length;
    }

    return alignUp(end, MIN_PAGE_SIZE);
}

/** Writes the tree as an imagefs image. */
function writeImage(tree: FsTree, outPath: string) {
    const inodes = collectInodes(tree.root);
    const inodeTableOff = FS_HEADER_SIZE;
    const dataStart = inodeTableOff + inodes.length * INODE_SIZE;
    const imageSize = placeData(inodes, dataStart);

    const fd = fs.openSync(outPath, "w");
    // Write the filesystem header.
    fs.writeSync(fd, encodeHeader(inodes.length, inodeTableOff, imageSize), 0, FS_HEADER_SIZE, 0);

    for (const inode of inodes) {
        // Write the inode entry.
        const inodeOff = inodeTableOff + inode.ino * INODE_SIZE;
        fs.writeSync(fd, encodeInode(inode), 0, INODE_SIZE, inodeOff);

        // Write the inode data.
        fs.writeSync(fd, inode.data, 0, inode.data.length, inode.imageOffset);
    }

    // Add a padding to the end of the image (if any).
    fs.ftruncateSync(fd, imageSize);
    fs.closeSync(fd);
}

export async function mkimagefs(outPath: string, sources: string[]) {
    const tree = new FsTree();
    for (const source of sources) {
        if (fs.statSync(source).isDirectory()) {
            tree.addHostDir(Buffer.from(source));
        } else {
            const tarball = await Bun.file(source).bytes();
            tree.addTarball(tarball);
        }
    }

    writeImage(tree, outPath);
}

// Usage: mkimagefs.ts out.disk dir1.tar.gz dir2.tar.zst overlay-dir1/ ...
async function main() {
    const { positionals } = parseArgs({ allowPositionals: true });
    const [outPath, ...sources] = positionals;
    if (!outPath || sources.length === 0) {
        console.error("usage: mkimagefs.ts <output image> <directory or tarball>...");
        process.exit(1);
    }

    await mkimagefs(outPath, sources);
}

if (import.meta.main) {
    await main();
}
