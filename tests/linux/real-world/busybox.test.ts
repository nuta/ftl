import { beforeAll, test } from "bun:test";

import { buildImageDisk, IMAGE_BUILD_TIMEOUT } from "../../helpers/image";
import { boot } from "../../helpers/vm";

let disk: string;

beforeAll(async () => {
    disk = await buildImageDisk("busybox");
}, IMAGE_BUILD_TIMEOUT);

test.skipIf(process.env.ARCH === "arm64")("shell script", async () => {
    using vm = await boot({
        disk,
        init: "/bin/sh -c",
        args: ["echo Hello from Busybox on $(uname)"],
    });
    await vm.waitForLog("Hello from Busybox on Linux\r\n");
});
