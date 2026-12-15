#![feature(tcp_linger)]

use std::process::ExitCode;

mod commands;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: easybox <command> [args...]");
        return ExitCode::FAILURE;
    }

    run(&args[1], &args[2..])
}

fn run(name: &str, args: &[String]) -> ExitCode {
    match name {
        "bench" => commands::bench::main(args),
        "cat" => commands::cat::main(args),
        "container" => commands::container::main(args),
        "echo" => commands::echo::main(args),
        "exit" => commands::exit::main(args),
        "httpd" => commands::httpd::main(args),
        "ls" => commands::ls::main(args),
        "meow" => commands::meow::main(args),
        "nc" => commands::nc::main(args),
        "pwd" => commands::pwd::main(args),
        "sh" => commands::sh::main(args),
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
