import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("connect over loopback", async () => {
    const { stdout } = await runGo`
        func main() {
            ln, err := net.Listen("tcp", "127.0.0.1:8080")
            if err != nil {
                log.Fatal(err)
            }

            go func() {
                conn, _ := ln.Accept()
                fmt.Fprint(conn, "hello")
                conn.Close()
            }()

            conn, err := net.Dial("tcp", "127.0.0.1:8080")
            if err != nil {
                log.Fatal(err)
            }

            data, _ := io.ReadAll(conn)
            fmt.Printf("got: %s\n", string(data))
        }
    `;

    expect(stdout).toBe("got: hello\n");
});
