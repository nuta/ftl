import * as fs from "node:fs";
import * as path from "node:path";
import { parseArgs } from "node:util";

function platform(): string {
    const arch = process.env.ARCH ?? "x64";
    switch (arch) {
        case "x64":
            return "linux/amd64";
        case "arm64":
            return "linux/arm64";
        default:
            throw new Error(`unsupported ARCH: ${arch}`);
    }
}

const PLATFORM = platform();
const CACHE_DIR = path.join(import.meta.dir, "..", "..", "..", "build", "cache", "oci");

const IS_TTY = process.stdout.isTTY;

function color(code: string, text: string): string {
    return IS_TTY ? `\x1b[${code}m${text}\x1b[0m` : text;
}

const bold = (text: string) => color("1", text);
const dim = (text: string) => color("2", text);
const green = (text: string) => color("32", text);
const blue = (text: string) => color("1;34", text);

function step(message: string) {
    console.log(`${blue("==>")} ${bold(message)}`);
}

function subStep(message: string) {
    console.log(`    ${message}`);
}

function formatElapsed(ms: number): string {
    if (ms < 1000) {
        return `${Math.floor(ms)}ms`;
    }

    return `${(ms / 1000).toFixed(3)}s`;
}

function formatSize(bytes: number): string {
    if (bytes < 100_000) {
        return `${(bytes / 1_000).toFixed(1)} KB`;
    }

    return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

async function timedSubStep<T>(message: string, fn: () => Promise<T>, status = (elapsed: string) => elapsed): Promise<T> {
    const start = performance.now();
    const render = (end: string) => {
        const elapsed = formatElapsed(performance.now() - start);
        const clearLine = IS_TTY ? "\r\x1b[K" : "";
        process.stdout.write(`${clearLine}    ${message} ${dim(`(${status(elapsed)})`)}${end}`);
    };

    const timer = IS_TTY ? setInterval(() => render(""), 31) : undefined;
    try {
        return await fn();
    } finally {
        clearInterval(timer);
        render("\n");
    }
}

// https://github.com/opencontainers/image-spec/blob/main/descriptor.md
interface Descriptor {
    digest: string;
    size: number;
}

// https://github.com/opencontainers/image-spec/blob/main/manifest.md
interface Manifest {
    layers: Descriptor[];
}

// https://github.com/opencontainers/image-spec/blob/main/image-index.md
interface ManifestDescriptor extends Descriptor {
    platform?: {
        os: string;
        architecture: string;
    }
}

// https://github.com/opencontainers/image-spec/blob/main/image-index.md
interface ImageIndex {
    manifests: ManifestDescriptor[];
}

class DockerHub {
    private token?: string;

    constructor(readonly repo: string) { }

    async manifest(reference: string): Promise<Manifest | ImageIndex> {
        const res = await this.get(`manifests/${reference}`);
        return await res.json();
    }

    async blob(digest: string, onProgress: (received: number) => void): Promise<Uint8Array<ArrayBuffer>> {
        const res = await this.get(`blobs/${digest}`);
        const chunks: Uint8Array<ArrayBuffer>[] = [];
        let received = 0;
        for await (const chunk of res.body!) {
            chunks.push(chunk);
            received += chunk.length;
            onProgress(received);
        }

        return await new Blob(chunks).bytes();
    }

    async authenticate(): Promise<string> {
        if (this.token) {
            return this.token;
        }

        const url = `https://auth.docker.io/token?service=registry.docker.io&scope=repository:${this.repo}:pull`;
        const res = await fetch(url);
        if (!res.ok) {
            throw new Error(`GET ${url}: ${res.status} ${res.statusText}`);
        }

        const { token } = (await res.json()) as { token: string };
        this.token = token;
        return token;
    }

    private async get(urlPath: string): Promise<Response> {
        const url = `https://registry-1.docker.io/v2/${this.repo}/${urlPath}`;
        const accept = [
            "application/vnd.oci.image.index.v1+json",
            "application/vnd.oci.image.manifest.v1+json",
            "application/vnd.docker.distribution.manifest.list.v2+json",
            "application/vnd.docker.distribution.manifest.v2+json",
        ].join(", ");

        const token = await this.authenticate();
        const headers = { accept, authorization: `Bearer ${token}` };
        const res = await fetch(url, { headers });
        if (!res.ok) {
            throw new Error(`GET ${url}: ${res.status} ${res.statusText}`);
        }

        return res;
    }
}

async function writeCacheFile(cachePath: string, data: string | Uint8Array) {
    const tmpPath = `${cachePath}.${process.pid}.tmp`;
    await Bun.write(tmpPath, data);
    fs.renameSync(tmpPath, cachePath);
}

async function fetchManifest(registry: DockerHub, tag: string): Promise<Manifest> {
    const cachePath = path.join(CACHE_DIR, "manifests", PLATFORM, registry.repo, `${tag}.json`);
    if (fs.existsSync(cachePath)) {
        subStep("Using cached manifest");
        return await Bun.file(cachePath).json();
    }

    let manifest = await timedSubStep(`Fetching ${tag} manifest`, () => {
        return registry.manifest(tag);
    });
    if ("manifests" in manifest) {
        // Multi-platform image. Pick the one for our platform.
        const entry = manifest.manifests.find((m) => {
            return `${m.platform?.os}/${m.platform?.architecture}` === PLATFORM;
        });

        if (entry === undefined) {
            throw new Error(`${registry.repo}:${tag}: no ${PLATFORM} image`);
        }

        // Fetch the manifest for the selected platform.
        manifest = await timedSubStep(`Fetching ${PLATFORM} manifest`, () => {
            return registry.manifest(entry.digest);
        });
        if ("manifests" in manifest) {
            throw new Error(`${registry.repo}:${tag}: nested image index`);
        }
    }

    await writeCacheFile(cachePath, JSON.stringify(manifest));
    return manifest;
}

async function fetchLayer(registry: DockerHub, layer: Descriptor, destPath: string, label: string) {
    const cachePath = path.join(CACHE_DIR, layer.digest.replace(":", "-"));
    if (fs.existsSync(cachePath)) {
        subStep(`${label} Cached ${dim(layer.digest)}`);
        fs.copyFileSync(cachePath, destPath);
        return;
    }

    let received = 0;
    const blob = await timedSubStep(`${label} ${bold("Downloading")}`, () => {
        return registry.blob(layer.digest, (bytes) => {
            received = bytes;
        });
    }, (elapsed) => {
        if (received < layer.size) {
            return `${formatSize(received)} / ${formatSize(layer.size)}`;
        }

        return `${formatSize(received)} in ${elapsed}`;
    });

    // Verify the digest.
    const [algorithm, hex] = layer.digest.split(":");
    const hasher = new Bun.CryptoHasher(algorithm as Bun.SupportedCryptoAlgorithms);
    hasher.update(blob);
    if (hasher.digest("hex") !== hex) {
        throw new Error(`digest mismatch: ${layer.digest}`);
    }

    // Save the blob to a file.
    await writeCacheFile(cachePath, blob);
    await Bun.write(destPath, blob);
}

function parseImageRef(image: string): { name: string; reference: string } {
    const [nameAndTag, digest] = image.split("@");
    const groups = nameAndTag.match(/^(?<name>.+?)(:(?<tag>[\w.-]+))?$/)?.groups;
    const name = groups?.name ?? "";
    const reference = digest ?? groups?.tag ?? "latest";
    return { name, reference };
}

export async function downloadContainerImage(image: string, outDir: string) {
    const { name, reference } = parseImageRef(image);
    const repo = name.includes("/") ? name : `library/${name}`;
    const registry = new DockerHub(repo);

    step(`Resolving ${repo}:${reference}`);
    const manifest = await fetchManifest(registry, reference);

    const total = manifest.layers.length;
    step(`Fetching ${total} layers`);
    fs.rmSync(outDir, { recursive: true, force: true });
    fs.mkdirSync(outDir, { recursive: true });
    for (const [i, layer] of manifest.layers.entries()) {
        const layerPath = path.join(outDir, `layer-${String(i).padStart(3, "0")}`);
        const label = dim(`[${i + 1}/${total}]`);
        await fetchLayer(registry, layer, layerPath, label);
    }

    console.log(`${green("==>")} ${bold(`Downloaded to: ${outDir}`)}`);
}

async function main() {
    const { positionals } = parseArgs({ allowPositionals: true });
    if (positionals.length !== 2) {
        console.error("usage: download-container-image.ts <image>[:tag|@digest] <output dir>");
        process.exit(1);
    }

    const [image, outDir] = positionals;
    await downloadContainerImage(image, outDir);
}

if (import.meta.main) {
    await main();
}
