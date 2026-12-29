import { $ } from "bun";
import * as fs from "node:fs";
import path from "node:path";
import { rootCertificates } from "node:tls";

import { mkimagefs } from "../../system/linux/tools/mkimagefs";
import { StdioStreamDecoder } from "./stdio";
import { boot } from "./vm";

const GO_DIR = path.join(__dirname, "..", "..", "build", "boot2go-tests");
const GOIMPORTS = "golang.org/x/tools/cmd/goimports@v0.30.0";
const RUN_TIMEOUT = 20_000;

function goArch(arch: string): string {
    switch (arch) {
        case "x64":
            return "amd64";
        case "arm64":
            return "arm64";
        default:
            throw new Error(`unsupported ARCH: ${arch}`);
    }
}

async function buildGoDisk(source: string): Promise<string> {
    const arch = process.env.ARCH ?? "x64";
    const goVersion = await $`go env GOVERSION`.text();

    // Include this file in the hash to rebuild disks when the build steps are
    // changed.
    const helper = fs.readFileSync(__filename, "utf8");
    const key = JSON.stringify([arch, goVersion, helper, source]);
    const hash = new Bun.CryptoHasher("sha256").update(key).digest("hex");
    const diskPath = path.join(GO_DIR, `${hash}.img`);
    if (fs.existsSync(diskPath)) {
        // Use the cached disk.
        return diskPath;
    }

    fs.mkdirSync(GO_DIR, { recursive: true });
    const tmpDir = fs.mkdtempSync(path.join(GO_DIR, "tmp-"));
    try {
        const rootfs = path.join(tmpDir, "rootfs");
        fs.mkdirSync(path.join(rootfs, "etc"), { recursive: true });

        // The DNS server in QEMU's user networking.
        fs.writeFileSync(path.join(rootfs, "etc", "resolv.conf"), "nameserver 10.0.2.3\n");

        // CA certificates for TLS.
        const certsDir = path.join(rootfs, "etc", "ssl", "certs");
        fs.mkdirSync(certsDir, { recursive: true });
        fs.writeFileSync(path.join(certsDir, "ca-certificates.crt"), rootCertificates.join("\n"));

        // Apply goimports.
        fs.writeFileSync(path.join(tmpDir, "main.go"), `package main\n${source}`);
        await $`go run ${GOIMPORTS} -w main.go`.cwd(tmpDir);

        // Build the program.
        await $`go build -o rootfs/init main.go`.cwd(tmpDir).env({
            ...process.env,
            CGO_ENABLED: "0",
            GOOS: "linux",
            GOARCH: goArch(arch),
        });

        // Create a disk image.
        const tmpDisk = path.join(tmpDir, "disk.img");
        await mkimagefs(tmpDisk, [rootfs]);
        fs.renameSync(tmpDisk, diskPath);
    } finally {
        fs.rmSync(tmpDir, { recursive: true, force: true });
    }

    return diskPath;
}

/**
 * Runs a Go program as the init process, and waits for it to exit.
 *
 * `package main` and imports are added automatically by goimports.
 */
export async function runGo(source: TemplateStringsArray) {
    if (source.raw.length !== 1) {
        throw new Error("runGo does not support ${} in the Go source");
    }

    const disk = await buildGoDisk(source.raw[0]);
    const stdio = new StdioStreamDecoder();
    using server = Bun.listen({
        hostname: "127.0.0.1",
        port: 0,
        socket: {
            data(_socket, data) {
                stdio.push(data);
            },
        },
    });

    using vm = await boot({
        disk,
        memory: 256,
        init: "/init",
        stdio: `10.0.2.2:${server.port}`,
    });

    const formatOutput = () => {
        return `stdout:\n${stdio.stdout}\nstderr:\n${stdio.stderr}\nserial log:\n${vm.log}`;
    };

    const timer = setTimeout(() => {
        stdio.exited.reject(new Error(`Go program timed out\n${formatOutput()}`));
    }, RUN_TIMEOUT);

    try {
        const exitCode = await stdio.exited.promise;
        if (exitCode !== 0) {
            throw new Error(`Go program exited with ${exitCode}\n${formatOutput()}`);
        }
    } finally {
        clearTimeout(timer);
    }

    return { stdout: stdio.stdout, stderr: stdio.stderr };
}
