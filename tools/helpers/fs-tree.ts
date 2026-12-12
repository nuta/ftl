import * as fs from "node:fs";
import * as tar from "./tarball";

const S_IFMT = 0o170000;
const S_IFDIR = 0o040000;
const S_IFREG = 0o100000;
const S_IFLNK = 0o120000;

const PERM_MASK = 0o7777;
const DEFAULT_DIR_PERM = 0o755;

class Path {
    static readonly ROOT = new Path([]);

    readonly components: readonly string[];

    constructor(path: string | string[]) {
        let names = path;
        if (typeof names === "string") {
            names = names.split("/");
        }

        // Normalize the path: "./path/to/../file" -> ["path", "file"]
        const components: string[] = [];
        for (const name of names) {
            if (name === "" || name === ".") {
                continue;
            }

            if (name === "..") {
                components.pop();
                continue;
            }

            components.push(name);
        }

        this.components = components;
    }

    join(name: string): Path {
        return new Path([...this.components, name]);
    }

    isRoot(): boolean {
        return this.components.length === 0;
    }

    parent(): Path {
        if (this.isRoot()) {
            throw new Error("root has no parent");
        }

        return new Path(this.components.slice(0, -1));
    }

    basename(): string {
        const name = this.components.at(-1);
        if (name === undefined) {
            throw new Error("root has no basename");
        }

        return name;
    }
}

export class FsObject {
    children = new Map<string, FsObject>();

    constructor(
        readonly mode: number,
        readonly mtime: number,
        readonly data: Buffer,
    ) { }

    static dir(perm: number, mtime: number): FsObject {
        return new FsObject(S_IFDIR | perm, mtime, Buffer.alloc(0));
    }

    static file(perm: number, mtime: number, contents: Buffer): FsObject {
        return new FsObject(S_IFREG | perm, mtime, contents);
    }

    static symlink(perm: number, mtime: number, target: Buffer): FsObject {
        return new FsObject(S_IFLNK | perm, mtime, target);
    }

    get type(): number {
        return this.mode & S_IFMT;
    }

    isDir(): boolean {
        return this.type === S_IFDIR;
    }

    isFile(): boolean {
        return this.type === S_IFREG;
    }
}


export class FsTree {
    root = FsObject.dir(DEFAULT_DIR_PERM, 0);

    lookup(path: Path): FsObject | undefined {
        // Traverse the tree from the root.
        let obj = this.root;
        for (const name of path.components) {
            const child = obj.children.get(name);
            if (child === undefined) {
                return undefined;
            }

            obj = child;
        }

        return obj;
    }

    mkdirp(path: Path): FsObject {
        // Traverse the tree from the root.
        let dir = this.root;
        for (const name of path.components) {
            let child = dir.children.get(name);

            // Create a new directory if it doesn't exist.
            if (child === undefined || !child.isDir()) {
                child = FsObject.dir(DEFAULT_DIR_PERM, 0);
                dir.children.set(name, child);
            }

            dir = child;
        }

        return dir;
    }

    put(path: Path, obj: FsObject) {
        const name = path.basename();
        const parent = this.mkdirp(path.parent());

        const existing = parent.children.get(name);
        if (existing !== undefined && existing.isDir() && obj.isDir()) {
            obj.children = existing.children;
        }

        parent.children.set(name, obj);
    }

    remove(path: Path) {
        const name = path.basename();
        const parent = this.lookup(path.parent());
        if (parent === undefined) {
            return;
        }

        parent.children.delete(name);
    }

    addTarball(bytes: Uint8Array<ArrayBuffer>) {
        const entries = tar.readTarball(bytes);

        // OCI opaque marker: ".wh..wh..opq" hides the directory contents, but
        // the directory itself is still alive.
        for (const entry of entries) {
            const path = new Path(entry.path);
            if (path.isRoot() || path.basename() !== ".wh..wh..opq") {
                continue;
            }

            // Clear the directory contents.
            const dir = this.mkdirp(path.parent());
            dir.children.clear();
        }


        for (const entry of entries) {
            this.addTarEntry(entry);
        }
    }

    private addTarEntry(entry: tar.Entry) {
        const path = new Path(entry.path);
        if (path.isRoot()) {
            return;
        }

        const name = path.basename();
        if (name === ".wh..wh..opq") {
            // Already handled in applyOpaqueWhiteouts.
            return;
        }

        // OCI whiteout: ".wh.<name>" deletes "<name>".
        if (name.startsWith(".wh.")) {
            const removedName = name.slice(".wh.".length);
            this.remove(path.parent().join(removedName));
            return;
        }

        switch (entry.type) {
            case "file":
                this.put(path, FsObject.file(entry.mode, entry.mtime, entry.data));
                break;
            case "dir":
                this.put(path, FsObject.dir(entry.mode, entry.mtime));
                break;
            case "symlink": {
                const target = Buffer.from(entry.linkPath, "latin1");
                this.put(path, FsObject.symlink(entry.mode, entry.mtime, target));
                break;
            }
            case "hardlink": {
                const target = this.lookup(new Path(entry.linkPath));
                if (target === undefined || target.isDir()) {
                    console.warn(`mkimagefs: skipping hard link ${entry.path} -> ${entry.linkPath}`);
                    return;
                }

                this.put(path, target);
                break;
            }
            default:
                console.warn(`mkimagefs: skipping ${entry.path} (unsupported tar entry)`);
        }
    }

    /** Copies the contents of `hostDir` into `dest` recursively. */
    addHostDir(hostDir: Buffer, dest = Path.ROOT) {
        for (const name of fs.readdirSync(hostDir, { encoding: "buffer" })) {
            const hostPath = Buffer.concat([hostDir, Buffer.from("/"), name]);
            this.addHostEntry(hostPath, dest.join(name.toString("latin1")));
        }
    }

    private addHostEntry(hostPath: Buffer, path: Path) {
        const stat = fs.lstatSync(hostPath);
        const perm = stat.mode & PERM_MASK;
        const mtime = Math.floor(stat.mtimeMs / 1000);

        if (stat.isDirectory()) {
            this.put(path, FsObject.dir(perm, mtime));
            this.addHostDir(hostPath, path);
            return;
        }

        if (stat.isSymbolicLink()) {
            const target = fs.readlinkSync(hostPath, { encoding: "buffer" });
            this.put(path, FsObject.symlink(perm, mtime, target));
            return;
        }

        if (stat.isFile()) {
            const contents = fs.readFileSync(hostPath);
            this.put(path, FsObject.file(perm, mtime, contents));
            return;
        }

        console.warn(`mkimagefs: skipping ${hostPath} (unsupported file type)`);
    }
}
