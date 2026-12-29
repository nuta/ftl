import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("notify", async () => {
    const { stdout } = await runGo`
        func main() {
            ch := make(chan os.Signal, 1)
            signal.Notify(ch, syscall.SIGUSR1)
            syscall.Kill(syscall.Getpid(), syscall.SIGUSR1)
            fmt.Println(<-ch)
        }
    `;

    expect(stdout).toBe("user defined signal 1\n");
});

test("ignore", async () => {
    const { stdout } = await runGo`
        func main() {
            signal.Ignore(syscall.SIGTERM)
            syscall.Kill(syscall.Getpid(), syscall.SIGTERM)
            time.Sleep(10 * time.Millisecond)
            fmt.Println("alive")
        }
    `;

    expect(stdout).toBe("alive\n");
});
