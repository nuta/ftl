import { describe, expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

describe("SOCK_STREAM", () => {
    test("echo", async () => {
        const { stdout } = await runGo`
            func main() {
                ln, err := net.Listen("unix", "/tmp/echo.sock")
                if err != nil {
                    log.Fatal(err)
                }

                // The echo server.
                go func() {
                    conn, err := ln.Accept()
                    if err != nil {
                        log.Fatal(err)
                    }

                    io.Copy(conn, conn)
                    conn.Close()
                }()

                // The echo client.
                conn, err := net.Dial("unix", "/tmp/echo.sock")
                if err != nil {
                    log.Fatal(err)
                }

                fmt.Fprint(conn, "hello")
                conn.(*net.UnixConn).CloseWrite()

                reply, err := io.ReadAll(conn)
                fmt.Printf("%s %v\n", reply, err)
            }
        `;

        expect(stdout).toBe("hello <nil>\n");
    });
});

describe("SOCK_SEQPACKET", () => {
    test("seqpacket preserves message boundaries", async () => {
        const { stdout } = await runGo`
            func main() {
                fds, err := syscall.Socketpair(syscall.AF_UNIX, syscall.SOCK_SEQPACKET, 0)
                if err != nil {
                    log.Fatal(err)
                }

                syscall.Write(fds[0], []byte("foo"))
                syscall.Write(fds[0], []byte("truncated"))
                syscall.Write(fds[0], []byte("bar"))

                buf := make([]byte, 5)
                for range 3 {
                    n, err := syscall.Read(fds[1], buf)
                    fmt.Printf("%s %v\n", buf[:n], err)
                }
            }
        `;

        expect(stdout).toBe("foo <nil>\ntrunc <nil>\nbar <nil>\n");
    });
});
