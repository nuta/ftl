#![feature(tcp_linger)]

use std::process::ExitCode;

mod commands;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: easybox <command> [args...]");
        return ExitCode::FAILURE;
    }

    let name = &args[1];
    match name.as_str() {
        "bench" => commands::bench::main(&args[2..]),
        "cat" => commands::cat::main(&args[2..]),
        "container" => commands::container::main(&args[2..]),
        "echo" => commands::echo::main(&args[2..]),
        "exit" => commands::exit::main(&args[2..]),
        "httpd" => commands::httpd::main(&args[2..]),
        "ls" => commands::ls::main(&args[2..]),
        "meow" => commands::meow::main(&args[2..]),
        "nc" => commands::nc::main(&args[2..]),
        "pwd" => commands::pwd::main(&args[2..]),
        "" => {
            eprintln!("usage: easybox <command> [args...]");
            ExitCode::FAILURE
        }
        _ => {
            eprintln!("easybox: unknown command: {name}");
            ExitCode::FAILURE
        }
    }
}
