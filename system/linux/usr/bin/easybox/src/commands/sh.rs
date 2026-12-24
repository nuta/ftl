use std::io::BufRead;
use std::io::Write;
use std::process::ExitCode;

pub fn main(_args: &[String]) -> ExitCode {
    println!("\nWelcome to FTL (system/linux)\n");

    let stdin = std::io::stdin();
    let mut line = String::new();
    loop {
        print_prompt();

        line.clear();
        match stdin.lock().read_line(&mut line) {
            Ok(0) => return ExitCode::SUCCESS,
            Ok(_) => {}
            Err(error) => {
                eprintln!("sh: {error}");
                return ExitCode::FAILURE;
            }
        }

        let mut words: Vec<String> = Vec::new();
        for word in line.split_whitespace() {
            words.push(word.to_string());
        }

        let Some(name) = words.first() else {
            continue;
        };

        let args = &words[1..];
        match name.as_str() {
            "exit" => return crate::commands::exit::main(args),
            "cd" => cd(args),
            _ => {
                let _ = crate::run(name, args);
            }
        }
    }
}

fn print_prompt() {
    let cwd = match std::env::current_dir() {
        Ok(path) => path.display().to_string(),
        Err(_) => "?".to_string(),
    };

    print!("\x1b[1;34m{cwd}\x1b[39m $\x1b[0m ");
    let _ = std::io::stdout().flush();
}

fn cd(args: &[String]) {
    let dir = match args.first() {
        Some(dir) => dir.as_str(),
        None => "/",
    };

    if let Err(error) = std::env::set_current_dir(dir) {
        eprintln!("cd: {dir}: {error}");
    }
}
