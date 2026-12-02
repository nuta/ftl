import { describe, test } from "bun:test";

import { boot, getAvailablePort } from "../helpers/vm";

describe("container", () => {
    test("stdout", async () => {
        const hostPort = await getAvailablePort();
        using vm = await boot({ hostPort, init: "/bin/easybox container /bin/easybox echo hello from container" });
        await vm.waitForLog("[container:stdout] hello from container");
    }, 5000);

    test("stderr", async () => {
        const hostPort = await getAvailablePort();
        using vm = await boot({ hostPort, init: "/bin/easybox container /bin/easybox cat /nonexistent" });
        await vm.waitForLog("[container:stderr] cat: /nonexistent:");
    }, 5000);

    test("exit status", async () => {
        const hostPort = await getAvailablePort();
        using vm = await boot({ hostPort, init: "/bin/easybox container /bin/easybox exit 42" });
        await vm.waitForLog("[container:exit] status 42");
    }, 5000);
});
