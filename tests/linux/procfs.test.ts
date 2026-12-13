import { test } from "bun:test";

import { boot } from "../helpers/vm";

test("/proc/version", async () => {
    using vm = await boot({ init: "/usr/bin/easybox cat /proc/version" });
    await vm.waitForLog("\r\nFTL version ");
});

test("/proc/mounts", async () => {
    using vm = await boot({ init: "/usr/bin/easybox cat /proc/mounts" });
    await vm.waitForLog("proc /proc proc rw 0 0");
});
