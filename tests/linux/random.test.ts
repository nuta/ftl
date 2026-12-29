import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("random bytes", async () => {
    const { stdout } = await runGo`
        func main() {
            buf := make([]byte, 16)
            _, err := rand.Read(buf)
            fmt.Println(err, bytes.Equal(buf, make([]byte, 16)))
        }
    `;

    expect(stdout).toBe("<nil> false\n");
});
