import { expect, test } from "bun:test";

import { runGo } from "../helpers/boot2go";

test("write and read", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", []byte("hello"), 0o644)
            data, err := os.ReadFile("/tmp/a")
            fmt.Println(err, string(data))
        }
    `;

    expect(stdout).toBe("<nil> hello\n");
});

test("rename", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", []byte("hello"), 0o644)
            err := os.Rename("/tmp/a", "/tmp/b")
            data, _ := os.ReadFile("/tmp/b")
            fmt.Println(err, string(data))
        }
    `;

    expect(stdout).toBe("<nil> hello\n");
});

test("remove", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", nil, 0o644)
            err := os.Remove("/tmp/a")
            _, statErr := os.Stat("/tmp/a")
            fmt.Println(err, errors.Is(statErr, os.ErrNotExist))
        }
    `;

    expect(stdout).toBe("<nil> true\n");
});

test("mkdir", async () => {
    const { stdout } = await runGo`
        func main() {
            err := os.Mkdir("/tmp/dir", 0o755)
            stat, _ := os.Stat("/tmp/dir")
            fmt.Println(err, stat.IsDir())
        }
    `;

    expect(stdout).toBe("<nil> true\n");
});

test("readdir", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", nil, 0o644)
            entries, _ := os.ReadDir("/tmp")
            for _, entry := range entries {
                fmt.Printf("entry: %s\n", entry.Name())
            }
        }
    `;

    expect(stdout).toBe("entry: a\n");
});

test("symlink", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", []byte("hello"), 0o644)
            err := os.Symlink("/tmp/a", "/tmp/b")
            data, _ := os.ReadFile("/tmp/b")
            fmt.Println(err, string(data))
        }
    `;

    expect(stdout).toBe("<nil> hello\n");
});

test("chdir", async () => {
    const { stdout } = await runGo`
        func main() {
            err := os.Chdir("/tmp")
            dir, _ := os.Getwd()
            fmt.Println(err, dir)
        }
    `;

    expect(stdout).toBe("<nil> /tmp\n");
});

test("append", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", []byte("a"), 0o644)
            f, _ := os.OpenFile("/tmp/a", os.O_WRONLY|os.O_APPEND, 0)
            f.WriteString("b")

            data, _ := os.ReadFile("/tmp/a")
            fmt.Println(string(data))
        }
    `;

    expect(stdout).toBe("ab\n");
});

test("truncate", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", []byte("hello"), 0o644)
            err := os.Truncate("/tmp/a", 2)
            data, _ := os.ReadFile("/tmp/a")
            fmt.Println(err, string(data))
        }
    `;

    expect(stdout).toBe("<nil> he\n");
});

test("chmod", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", nil, 0o644)
            err := os.Chmod("/tmp/a", 0o700)
            info, _ := os.Stat("/tmp/a")
            fmt.Println(err, info.Mode())
        }
    `;

    expect(stdout).toBe("<nil> -rwx------\n");
});

test("hard link", async () => {
    const { stdout } = await runGo`
        func main() {
            os.WriteFile("/tmp/a", []byte("hello"), 0o644)
            err := os.Link("/tmp/a", "/tmp/b")
            os.Remove("/tmp/a")
            data, _ := os.ReadFile("/tmp/b")
            fmt.Println(err, string(data))
        }
    `;

    expect(stdout).toBe("<nil> hello\n");
});
