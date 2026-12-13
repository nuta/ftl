import { describe, test } from "bun:test";

import { boot } from "../helpers/vm";

describe("container", () => {
    test("stdout", async () => {
        using vm = await boot({ init: "/usr/bin/easybox container /usr/bin/easybox echo hello from container" });
        await vm.waitForLog("[container:stdout] hello from container");
    }, 5000);

    test("stderr", async () => {
        using vm = await boot({ init: "/usr/bin/easybox container /usr/bin/easybox cat /nonexistent" });
        await vm.waitForLog("[container:stderr] cat: /nonexistent:");
    }, 5000);

    test("exit status", async () => {
        using vm = await boot({ init: "/usr/bin/easybox container /usr/bin/easybox exit 42" });
        await vm.waitForLog("[container:exit] status 42");
    }, 5000);
});
