#![forbid(unsafe_code)]
use sigmaos_id::{render, IdOpts};
use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "--version") {
        println!("Usage: id [OPTION]... [USER]\n\nPrint user and group identity information.\n\n  -a             ignore, for compatibility\n  -Z, --context  print security context (unsupported)\n  -g, --group    print only the effective group ID\n  -G, --groups   print all group IDs\n  -n, --name     print names instead of numbers\n  -r, --real     print the real ID instead of effective\n  -u, --user     print only the effective user ID\n      --help        display this help and exit\n      --version     output version information and exit");
        return ExitCode::SUCCESS;
    }
    let mut o = IdOpts::default();
    let mut user: Option<String> = None;
    for a in &args {
        match a.as_str() {
            "-u" | "--user" => o.user = true,
            "-g" | "--group" => o.group = true,
            "-G" | "--groups" => o.groups_all = true,
            "-n" | "--name" => o.names = true,
            "-r" | "--real" => o.real = true,
            "-Z" | "--context" => o.context = true,
            "-a" => {}
            s if s.starts_with('-') && s.len() > 1 => {
                let mut ok = true;
                for c in s[1..].chars() {
                    match c {
                        'u' => o.user = true,
                        'g' => o.group = true,
                        'G' => o.groups_all = true,
                        'n' => o.names = true,
                        'r' => o.real = true,
                        'Z' => o.context = true,
                        'a' => {}
                        _ => ok = false,
                    }
                }
                if !ok {
                    eprintln!("id: invalid option -- '{}'", &s[1..2]);
                    return ExitCode::from(1);
                }
            }
            _ => user = Some(a.clone()),
        }
    }
    match render(&o, user.as_deref()) {
        Ok(s) => {
            if !s.is_empty() {
                println!("{s}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(io::stderr(), "id: {e}");
            ExitCode::from(1)
        }
    }
}
