import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("outbound HTTP", async () => {
    const { stdout } = await runGo`
        func main() {
            resp, err := http.Get("http://connectivitycheck.gstatic.com/generate_204")
            if err != nil {
                log.Fatal(err)
            }

            fmt.Printf("HTTP status: %d\n", resp.StatusCode)
        }
    `;

    expect(stdout).toBe("HTTP status: 204\n");
});

test("outbound HTTPS", async () => {
    const { stdout } = await runGo`
        func main() {
            resp, err := http.Get("https://connectivitycheck.gstatic.com/generate_204")
            if err != nil {
                log.Fatal(err)
            }

            fmt.Printf("HTTP status: %d\n", resp.StatusCode)
        }
    `;

    expect(stdout).toBe("HTTP status: 204\n");
});
