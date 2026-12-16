import { beforeAll, expect, test } from "bun:test";

import { buildImageDisk, IMAGE_BUILD_TIMEOUT } from "../../helpers/image";
import { boot, getAvailablePort } from "../../helpers/vm";

let disk: string;

beforeAll(async () => {
    disk = await buildImageDisk("caddy:alpine");
}, IMAGE_BUILD_TIMEOUT);

test.skipIf(process.env.ARCH === "arm64")("serves the default page", async () => {
    const hostPort = await getAvailablePort();
    using vm = await boot({
        disk,
        hostPort,
        memory: 256,
        init: "/usr/bin/caddy run --config /etc/caddy/Caddyfile --adapter caddyfile",
    });

    await vm.waitForLog("serving initial configuration");

    const resp = await fetch(`http://127.0.0.1:${hostPort}`, {
        signal: AbortSignal.timeout(1000),
    });
    expect(resp.status).toBe(200);
    expect(await resp.text()).toContain("<title>Caddy works!</title>");
});
