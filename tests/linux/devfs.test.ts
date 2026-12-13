import { test } from "bun:test";

import { boot } from "../helpers/vm";

test("/dev/null", async () => {
    using vm = await boot({ init: "/usr/bin/easybox cat /dev/null" });
    // TODO: better assertion
    await vm.waitForLog("init process exited with status 0");
});
