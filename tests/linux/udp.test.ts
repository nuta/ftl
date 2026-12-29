import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("send over loopback", async () => {
    const { stdout } = await runGo`
        func main() {
            server, err := net.ListenPacket("udp", "127.0.0.1:8080")
            if err != nil {
                log.Fatal(err)
            }

            client, err := net.Dial("udp", "127.0.0.1:8080")
            if err != nil {
                log.Fatal(err)
            }
            fmt.Fprint(client, "hello")

            buf := make([]byte, 16)
            n, _, _ := server.ReadFrom(buf)
            fmt.Println(string(buf[:n]))
        }
    `;

    expect(stdout).toBe("hello\n");
});
