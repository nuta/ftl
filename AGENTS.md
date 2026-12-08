## Intro

This is FTL operating system, a modern Exokernel where traditional OS kernel features such as file systems and TCP/IP, system call handling, are isolated to userspace library OS. The kernel is not minimal (bigger than microkernels), but is kept small to be secure, and provides some hardware resource multiplexing, such as disks / network cards.

Userspace OS library is shared among processes (1 userspace OS per container). The kernel jumps to the library OS when a process invokes system calls or cause page faults / other exceptions.

## Directory structure

- The kernel: `kernel/`
- Userspace OSes: `system/`
- Linux binary-compatible userspace OS: `system/linux` (called *"Linux system"*)
- In-kernel device drivers: `drivers/`
- Libraries: `libs/`

## Commands

- Build and run on QEMU: `./run.sh` (note: doesn't exit until you Ctrl-A X)
- Build only: `./build.sh`
- Release build: `RELEASE=1 ./build.sh`

## Testing

- Unit tests: `cargo test`
- Run e2e tests: `./test.sh` (see `tests/*.test.ts`)
- Run benchmarks: `./bench.sh` (uses QEMU's `-icount shift=0` to make scores deterministic)

## GitHub issues / PRs

Do not create GitHub issues / PRs. They are for humans. If the user forced you to do so,
add the `[AI-GENERATED]` prefix to the title.

## Coding rules

- Prefer simple `for` over iterators.
- Prefer `match` over `Option`/`Result` combinators that take closures (`is_some_and`, `and_then`, ...).
- Use `let ... else` for early returns.
- Prefer new types (`struct HandleId(usize)`) over raw types (`usize`).
- Prefer enums over booleans, unless boolean is more appropriate (e.g. `is_empty`).
- Avoid too much logic in one line. Split into multiple lines.

### Rules in `kernel/`

- Avoid out-of-memory panics in liballoc containers. Use `Vec::try_reserve` and similar `try_*` methods.
- Do not `panic!`. Handle error cases gracefully, not `unwrap`/`expect`.

### Rules in `drivers/`

- Dynamic allocaitons (`extern crate alloc`) are prohibited. Use `ftl_driver::env::Env` is what you may use.
- Do not `panic!`. Handle error cases gracefully, not `unwrap`/`expect`.
