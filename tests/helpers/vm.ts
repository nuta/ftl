import { EventEmitter, once } from "node:events";
import path from "node:path";
import * as net from "node:net";

export async function getAvailablePort(): Promise<number> {
    const server = net.createServer();
    await new Promise<void>((resolve, reject) => {
        server.once("error", reject);
        server.listen(0, "127.0.0.1", resolve);
    });

    const address = server.address();
    if (!address || typeof address === "string") {
        throw new Error("failed to allocate a port");
    }

    await new Promise<void>((resolve) => server.close(() => resolve()));
    return address.port;
}

type Accel = "tcg" | "hvf";

function defaultAccel(): Accel {
    if (process.env.ACCEL === "tcg") {
        return "tcg";
    }

    const isAppleSilicon = process.platform === "darwin" && process.arch === "arm64";
    if (isAppleSilicon && process.env.ARCH === "arm64") {
        return "hvf";
    }

    return "tcg";
}

interface QemuArgs {
    accel?: Accel;
    hostPort?: number;
    guestPort?: number;
    init: string;
    args?: string[];
    smp?: number;
    memory?: number;
    disk?: string;
    stdio?: string;
    extra?: string[];
}

function buildCmdline(init: string, args: string[], stdio?: string): string {
    let cmdline = `ftl.run="${init}"`;
    for (const arg of args) {
        if (arg.includes('"')) {
            throw new Error(`ftl.arg must not contain '"': ${arg}`);
        }

        cmdline += ` ftl.arg="${arg}"`;
    }

    if (stdio) {
        cmdline += ` ftl.stdio=${stdio}`;
    }

    return cmdline;
}

function archQemuArgs(memory: number | undefined, accel: Accel): string[] {
    const arch = process.env.ARCH ?? "x64";
    switch (arch) {
        case "x64":
            return [
                "qemu-system-x86_64",
                "-m", `${memory ?? 32}`,
                "-machine", "microvm,acpi=off",
                "-cpu", "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+fsgsbase,+xsave,+xsaveopt,+smep,+smap,+rdrand,+rdtscp",
                "-kernel", "ftl.elf",
                "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
            ];
        case "arm64":
            return [
                "qemu-system-aarch64",
                "-m", `${memory ?? 128}`,
                "-machine", "virt,gic-version=3",
                "-cpu", accel === "hvf" ? "host" : "neoverse-v1",
                "-kernel", "ftl.bin",
            ];
        default:
            throw new Error(`unsupported ARCH: ${arch}`);
    }
}

export function buildQemuArgs({
    accel = "tcg",
    hostPort,
    guestPort = 80,
    init,
    args = [],
    smp = 1,
    memory,
    disk = "disk.img",
    stdio,
    extra = [],
}: QemuArgs) {
    return [
        ...archQemuArgs(memory, accel),
        "-accel", accel,
        "-smp", `${smp}`,
        "-initrd", "system.elf",
        "-append", buildCmdline(init, args, stdio),
        "-nographic",
        "-serial", "mon:stdio",
        "--no-reboot",
        "-netdev", hostPort ? `user,id=net0,hostfwd=tcp:127.0.0.1:${hostPort}-:${guestPort}` : "user,id=net0",
        "-device", "virtio-net-device,netdev=net0",
        "-drive", `id=blk0,file=${disk},format=raw,if=none,readonly=on`,
        "-device", "virtio-blk-device,drive=blk0",
        ...extra,
    ]
}

export interface BootParams {
    hostPort?: number;
    guestPort?: number;
    init: string;
    args?: string[];
    smp?: number;
    memory?: number;
    disk?: string;
    /** The `ip:port` to send stdout/stderr/exit status to (ftl.stdio). */
    stdio?: string;
}

export async function boot(params: BootParams) {
    const qemu = Bun.spawn(buildQemuArgs({ accel: defaultAccel(), ...params }), {
        cwd: path.join(__dirname, "..", ".."),
        stdin: "ignore",
        stdout: "pipe",
        stderr: "pipe",
    });

    let output = "";
    const events = new EventEmitter();
    const readStream = async (stream: ReadableStream<Uint8Array>) => {
        for await (const chunk of stream) {
            output += new TextDecoder().decode(chunk);
            events.emit("update");
        }
    };

    readStream(qemu.stdout);
    readStream(qemu.stderr);
    qemu.exited.then(() => events.emit("update"));

    return {
        get log() {
            return output;
        },
        async waitForLog(text: string) {
            while (!output.includes(text)) {
                if (qemu.exitCode !== null) {
                    throw new Error(`QEMU exited with ${qemu.exitCode}:\n${output}`);
                }

                await once(events, "update");
            }
        },
        [Symbol.dispose]() {
            qemu.kill();
        },
    };
}
