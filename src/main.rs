// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI for the SigmaOS `id` port — faithful to GNU coreutils id:
//! getopt_long "agnruzGZ" (permuting unless POSIXLY_CORRECT),
//! long-option unique-prefix matching, verbatim argv[0] diagnostics,
//! and GNU-exact --help/--version text.
#![forbid(unsafe_code)]

use sigmaos_id::{lc_messages_is_en, run_id, selinux_enabled, IdOpts};
use std::env;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;

fn prog() -> Vec<u8> {
    env::args_os()
        .next()
        .map(|s| s.as_bytes().to_vec())
        .unwrap_or_else(|| b"id".to_vec())
}

fn stderr_write(b: &[u8]) {
    let _ = std::io::stderr().write_all(b);
}

const HELP: &str = r#"Usage: %s [OPTION]... [USER]...
Print user and group information for each specified USER,
or (when USER omitted) for the current process.

  -a             ignore, for compatibility with other versions
  -Z, --context  print only the security context of the process
  -g, --group    print only the effective group ID
  -G, --groups   print all group IDs
  -n, --name     print a name instead of a number, for -ugG
  -r, --real     print the real ID instead of the effective ID, with -ugG
  -u, --user     print only the effective user ID
  -z, --zero     delimit entries with NUL characters, not whitespace;
                   not permitted in default format
      --help        display this help and exit
      --version     output version information and exit

Without any OPTION, print some useful set of identified information.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
"#;

const HELP_TAIL: &str = "Full documentation <https://www.gnu.org/software/coreutils/id>\nor available locally via: info '(coreutils) id invocation'\n";

const TRANSLATION_BUGS: &str =
    "Report any translation bugs to <https://translationproject.org/team/>\n";

const VERSION: &str = "id (GNU coreutils) 9.4\n\
Copyright (C) 2023 Free Software Foundation, Inc.\n\
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.\n\
\n\
Written by Arnold Robbins and David MacKenzie.\n";

fn usage_success() -> ! {
    let p = prog();
    let mut out = Vec::new();
    // HELP contains one %s for program_name.
    let mut rest = HELP.as_bytes();
    if let Some(i) = rest.windows(2).position(|w| w == b"%s") {
        out.extend_from_slice(&rest[..i]);
        out.extend_from_slice(&p);
        rest = &rest[i + 2..];
    }
    out.extend_from_slice(rest);
    if !lc_messages_is_en() {
        out.extend_from_slice(TRANSLATION_BUGS.as_bytes());
    }
    out.extend_from_slice(HELP_TAIL.as_bytes());
    let _ = std::io::stdout().write_all(&out);
    std::process::exit(0);
}

fn try_help() -> ! {
    let mut m = b"Try '".to_vec();
    m.extend_from_slice(&prog());
    m.extend_from_slice(b" --help' for more information.\n");
    stderr_write(&m);
    std::process::exit(1);
}

fn getopt_error(msg: &[u8]) -> ! {
    let mut m = prog();
    m.extend_from_slice(b": ");
    m.extend_from_slice(msg);
    m.push(b'\n');
    stderr_write(&m);
    try_help();
}

struct LongOpt {
    name: &'static [u8],
    code: i32,
}

// Order matches id.c longopts[] — ambiguous-option messages list
// possibilities in this order.
const LONGOPTS: &[LongOpt] = &[
    LongOpt {
        name: b"context",
        code: b'Z' as i32,
    },
    LongOpt {
        name: b"group",
        code: b'g' as i32,
    },
    LongOpt {
        name: b"groups",
        code: b'G' as i32,
    },
    LongOpt {
        name: b"name",
        code: b'n' as i32,
    },
    LongOpt {
        name: b"real",
        code: b'r' as i32,
    },
    LongOpt {
        name: b"user",
        code: b'u' as i32,
    },
    LongOpt {
        name: b"zero",
        code: b'z' as i32,
    },
    LongOpt {
        name: b"help",
        code: -2,
    },
    LongOpt {
        name: b"version",
        code: -3,
    },
];

fn apply_code(o: &mut IdOpts, code: i32) {
    match code {
        c if c == b'a' as i32 => {}
        c if c == b'Z' as i32 => {
            // id.c: -Z is rejected at parse time on non-SELinux kernels.
            if !selinux_enabled() {
                let mut m = prog();
                m.extend_from_slice(b": --context (-Z) works only on an SELinux-enabled kernel\n");
                stderr_write(&m);
                std::process::exit(1);
            }
            o.just_context = true;
        }
        c if c == b'g' as i32 => o.just_group = true,
        c if c == b'G' as i32 => o.just_group_list = true,
        c if c == b'n' as i32 => o.use_name = true,
        c if c == b'r' as i32 => o.use_real = true,
        c if c == b'u' as i32 => o.just_user = true,
        c if c == b'z' as i32 => o.opt_zero = true,
        -2 => usage_success(),
        -3 => {
            let _ = std::io::stdout().write_all(VERSION.as_bytes());
            std::process::exit(0);
        }
        _ => unreachable!(),
    }
}

/// getopt_long("agnruzGZ") — permuting unless POSIXLY_CORRECT is set,
/// unique-prefix long options, "--" ends options.
fn parse_args(args: &[Vec<u8>]) -> (IdOpts, Vec<Vec<u8>>) {
    let mut o = IdOpts::default();
    let mut specs: Vec<Vec<u8>> = Vec::new();
    // POSIXLY_CORRECT makes getopt stop at the first non-option.
    let posix = env::var_os("POSIXLY_CORRECT").is_some();
    let mut options = true;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if options && a.as_slice() == b"--" {
            options = false;
        } else if options && a.len() > 2 && a[0] == b'-' && a[1] == b'-' {
            let body = &a[2..];
            let eq = body.iter().position(|&b| b == b'=');
            let (name, inline_arg) = match eq {
                Some(p) => (&body[..p], Some(&body[p + 1..])),
                None => (body, None),
            };
            if name.is_empty() {
                getopt_error(b"unrecognized option '--'");
            }
            let mut found: Option<&LongOpt> = LONGOPTS.iter().find(|o| o.name == name);
            if found.is_none() {
                let matches: Vec<&LongOpt> = LONGOPTS
                    .iter()
                    .filter(|o| o.name.len() > name.len() && o.name.starts_with(name))
                    .collect();
                if matches.len() == 1 {
                    found = Some(matches[0]);
                } else if matches.len() > 1 {
                    let mut msg = b"option '--".to_vec();
                    msg.extend_from_slice(body);
                    msg.extend_from_slice(b"' is ambiguous; possibilities:");
                    for m in &matches {
                        msg.extend_from_slice(b" '--");
                        msg.extend_from_slice(m.name);
                        msg.push(b'\'');
                    }
                    getopt_error(&msg);
                }
            }
            match found {
                None => {
                    let mut msg = b"unrecognized option '--".to_vec();
                    msg.extend_from_slice(body);
                    msg.push(b'\'');
                    getopt_error(&msg);
                }
                Some(lo) => {
                    if inline_arg.is_some() {
                        let mut msg = b"option '--".to_vec();
                        msg.extend_from_slice(lo.name);
                        msg.extend_from_slice(b"' doesn't allow an argument");
                        getopt_error(&msg);
                    }
                    apply_code(&mut o, lo.code);
                }
            }
        } else if options && a.len() > 1 && a[0] == b'-' {
            for &c in &a[1..] {
                match c {
                    b'a' | b'g' | b'G' | b'n' | b'r' | b'u' | b'z' | b'Z' => {
                        apply_code(&mut o, c as i32)
                    }
                    _ => {
                        let mut msg = b"invalid option -- '".to_vec();
                        msg.push(c);
                        msg.push(b'\'');
                        getopt_error(&msg);
                    }
                }
            }
        } else {
            if posix {
                options = false;
            }
            specs.push(a.clone());
        }
        i += 1;
    }
    (o, specs)
}

fn main() -> ExitCode {
    let args: Vec<Vec<u8>> = env::args_os()
        .skip(1)
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let (mut o, specs) = parse_args(&args);
    o.finalize();
    let r = run_id(&prog(), &specs, &o);
    let _ = io::stdout().write_all(&r.out);
    let _ = io::stderr().write_all(&r.err);
    ExitCode::from(r.code as u8)
}
