import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("pipe", async () => {
    const { stdout } = await runGo`
        func main() {
            r, w, _ := os.Pipe()
            fmt.Fprint(w, "hello")
            w.Close()

            data, _ := io.ReadAll(r)
            fmt.Println(string(data))
        }
    `;

    expect(stdout).toBe("hello\n");
});
