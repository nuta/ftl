import { test } from "bun:test";

import { boot } from "./helpers/vm";

test.skipIf(process.env.ARCH === "arm64")("SMP boots", async () => {
    using vm = await boot({ init: "/usr/bin/easybox echo Hello World", smp: 4 });
    await vm.waitForLog("[kernel    ] CPU 1 is online\r\n");
    await vm.waitForLog("[kernel    ] CPU 2 is online\r\n");
    await vm.waitForLog("[kernel    ] CPU 3 is online\r\n");
    await vm.waitForLog("Hello World\r\n");
}, 5000);
