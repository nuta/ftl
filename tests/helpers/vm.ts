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

interface QemuArgs {
    hostPort?: number;
    guestPort?: number;
    init: string;
    args?: string[];
    smp?: number;
    memory?: number;
    disk?: string;
    extra?: string[];
}

function buildCmdline(init: string, args: string[]): string {
    let cmdline = `ftl.run="${init}"`;
    for (const arg of args) {
        if (arg.includes('"')) {
            throw new Error(`ftl.arg must not contain '"': ${arg}`);
        }

        cmdline += ` ftl.arg="${arg}"`;
    }

    return cmdline;
}

export function buildQemuArgs({
    hostPort,
    guestPort = 80,
    init,
    args = [],
    smp = 1,
    memory = 32,
    disk = "disk.img",
    extra = [],
}: QemuArgs) {
    return [
        "qemu-system-x86_64",
        "-machine", "microvm,acpi=off",
        "-m", `${memory}`,
        "-smp", `${smp}`,
        "-cpu", "qemu64,+fsgsbase,+xsave,+xsaveopt,+smep,+smap,+rdrand,+rdtscp",
        "-kernel", "ftl.elf",
        "-initrd", "system.elf",
        "-append", buildCmdline(init, args),
        "-nographic",
        "-serial", "mon:stdio",
        "--no-reboot",
        "-device", "isa-debug-exit,iobase=0x501,iosize=0x04",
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
}

export async function boot(params: BootParams) {
    const qemu = Bun.spawn(buildQemuArgs(params), {
        cwd: path.join(__dirname, "..", ".."),
        stdin: "ignore",
        stdout: "pipe",
        stderr: "pipe",
    });

    let output = "";
    const readStream = async (stream: ReadableStream<Uint8Array>) => {
        for await (const chunk of stream) {
            output += new TextDecoder().decode(chunk);
        }
    };

    readStream(qemu.stdout);
    readStream(qemu.stderr);

    return {
        async waitForLog(text: string) {
            while (!output.includes(text)) {
                if (qemu.exitCode !== null) {
                    throw new Error(`QEMU exited with ${qemu.exitCode}:\n${output}`);
                }

                await Bun.sleep(200); // FIXME: emit event instead of polling
            }
        },
        [Symbol.dispose]() {
            qemu.kill();
        },
    };
}
