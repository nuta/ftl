import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("threads", async () => {
    const { stdout } = await runGo`
        func main() {
            ch := make(chan byte)
            for _, c := range []byte("ABCD") {
                go func() {
                    // Encourage the Go runtime to spawn more threads.
                    runtime.LockOSThread()

                    ch <- c
                }()
            }

            got := []byte{<-ch, <-ch, <-ch, <-ch}
            slices.Sort(got)
            fmt.Println(string(got))
        }
    `;

    expect(stdout).toBe("ABCD\n");
});
