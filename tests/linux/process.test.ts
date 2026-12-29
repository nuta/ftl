import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("fork/exec", async () => {
    const { stdout } = await runGo`
        func main() {
            if len(os.Args) > 1 {
                fmt.Printf("child: %s\n", os.Args[1])
                return
            }

            out, _ := exec.Command("/init", "hi").Output()
            fmt.Print(string(out))
        }
    `;

    expect(stdout).toBe("child: hi\n");
});

test("exit status", async () => {
    const { stdout } = await runGo`
        func main() {
            if len(os.Args) > 1 {
                os.Exit(42)
            }

            err := exec.Command("/init", "hi").Run()
            fmt.Printf("exit status: %v\n", err)
        }
    `;

    expect(stdout).toBe("exit status: exit status 42\n");
});

test("stdin", async () => {
    const { stdout } = await runGo`
        func main() {
            if len(os.Args) > 1 {
                io.Copy(os.Stdout, os.Stdin)
                return
            }

            cmd := exec.Command("/init", "child")
            cmd.Stdin = strings.NewReader("hello")
            out, _ := cmd.Output()
            fmt.Print(string(out))
        }
    `;

    expect(stdout).toBe("hello");
});

test("kill", async () => {
    const { stdout } = await runGo`
        func main() {
            if len(os.Args) > 1 {
                time.Sleep(time.Minute)
                return
            }

            cmd := exec.Command("/init", "child")
            cmd.Start()
            cmd.Process.Kill()
            fmt.Println(cmd.Wait())
        }
    `;

    expect(stdout).toBe("signal: killed\n");
});

test("environment variable", async () => {
    const { stdout } = await runGo`
        func main() {
            if len(os.Args) > 1 {
                fmt.Println(os.Getenv("GREETING"))
                return
            }

            cmd := exec.Command("/init", "child")
            cmd.Env = []string{"GREETING=hello"}
            out, _ := cmd.Output()
            fmt.Print(string(out))
        }
    `;

    expect(stdout).toBe("hello\n");
});

test("parent pid", async () => {
    const { stdout } = await runGo`
        func main() {
            if len(os.Args) > 1 {
                fmt.Print(os.Getppid())
                return
            }

            out, _ := exec.Command("/init", "child").Output()
            fmt.Println(string(out) == strconv.Itoa(os.Getpid()))
        }
    `;

    expect(stdout).toBe("true\n");
});
