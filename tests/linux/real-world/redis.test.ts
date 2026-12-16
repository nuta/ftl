import { RedisClient } from "bun";
import { beforeAll, expect, test } from "bun:test";

import { buildImageDisk, IMAGE_BUILD_TIMEOUT } from "../../helpers/image";
import { boot, getAvailablePort } from "../../helpers/vm";

let disk: string;

beforeAll(async () => {
    disk = await buildImageDisk("redis:alpine");
}, IMAGE_BUILD_TIMEOUT);

test.skipIf(process.env.ARCH === "arm64")("set and get a key", async () => {
    const hostPort = await getAvailablePort();
    using vm = await boot({
        disk,
        hostPort,
        guestPort: 6379,
        memory: 256,
        init: "/usr/local/bin/redis-server --protected-mode no",
    });

    await vm.waitForLog("Ready to accept connections");

    const client = new RedisClient(`redis://127.0.0.1:${hostPort}`);
    try {
        await client.set("greeting", "Hello from Redis");
        expect(await client.get("greeting")).toBe("Hello from Redis");

        expect(await client.incr("counter")).toBe(1);
        expect(await client.incr("counter")).toBe(2);
    } finally {
        client.close();
    }
});
