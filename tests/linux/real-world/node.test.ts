import { beforeAll, test } from "bun:test";

import { buildImageDisk, IMAGE_BUILD_TIMEOUT } from "../../helpers/image";
import { boot } from "../../helpers/vm";

let disk: string;

beforeAll(async () => {
    disk = await buildImageDisk("node:alpine");
}, IMAGE_BUILD_TIMEOUT);

test.skipIf(process.env.ARCH === "arm64")("run a script", async () => {
    using vm = await boot({
        disk,
        memory: 512,
        init: "/usr/local/bin/node -e",
        args: ["console.log('Hello ' + 'from Node.js')"],
    });

    await vm.waitForLog("Hello from Node.js");
});
