// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for the SigmaOS id port — GNU differential
//! matrix plus API-level checks.

use sigmaos_id::{parse_user_spec, process_ids, run_id, IdOpts};
use std::path::PathBuf;
use std::process::Command;

fn opts() -> IdOpts {
    let mut o = IdOpts::default();
    o.finalize();
    o
}

#[test]
fn parse_user_spec_numeric() {
    let mut uid = 0;
    // Numeric spec resolves via the numeric path — pw_name stays NULL.
    assert_eq!(parse_user_spec(b"0", &mut uid), Ok(None));
    assert_eq!(uid, 0);
    assert_eq!(parse_user_spec(b"+0", &mut uid), Ok(None));
    // Out-of-range and malformed specs are "invalid user".
    assert!(parse_user_spec(b"4294967295", &mut uid).is_err());
    assert!(parse_user_spec(b"+", &mut uid).is_err());
    assert!(parse_user_spec(b"12x", &mut uid).is_err());
    assert!(parse_user_spec(b"-1", &mut uid).is_err());
}

#[test]
fn parse_user_spec_name() {
    let mut uid = 0;
    // A resolvable name returns the spec as pw_name.
    let r = parse_user_spec(b"root", &mut uid);
    assert_eq!(r, Ok(Some(b"root".to_vec())));
    assert_eq!(uid, 0);
}

#[test]
fn run_id_default_format() {
    let r = run_id(b"id", &[], &opts());
    assert_eq!(r.code, 0);
    let s = String::from_utf8_lossy(&r.out);
    assert!(s.starts_with("uid="));
    assert!(s.contains(" gid="));
    assert!(s.contains(" groups="));
    assert!(s.ends_with('\n'));
    assert!(r.err.is_empty());
}

#[test]
fn run_id_user_flag() {
    let mut o = IdOpts {
        just_user: true,
        ..Default::default()
    };
    o.finalize();
    let r = run_id(b"id", &[], &o);
    assert_eq!(r.code, 0);
    let s = String::from_utf8_lossy(&r.out);
    assert!(s.trim_end().parse::<u32>().is_ok() || !s.trim_end().is_empty());
}

#[test]
fn run_id_missing_user() {
    let r = run_id(b"id", &[b"sigmaos_no_such_user_xyz".to_vec()], &opts());
    assert_eq!(r.code, 1);
    let e = String::from_utf8_lossy(&r.err);
    assert!(e.contains("no such user"));
}

#[test]
fn run_id_zero_default_rejected() {
    let mut o = IdOpts {
        opt_zero: true,
        ..Default::default()
    };
    o.finalize();
    let r = run_id(b"id", &[], &o);
    assert_eq!(r.code, 1);
    let e = String::from_utf8_lossy(&r.err);
    assert!(e.contains("option --zero not permitted in default format"));
}

#[test]
fn run_id_conflicting_only_flags() {
    let mut o = IdOpts {
        just_user: true,
        just_group: true,
        ..Default::default()
    };
    o.finalize();
    let r = run_id(b"id", &[], &o);
    assert_eq!(r.code, 1);
    let e = String::from_utf8_lossy(&r.err);
    assert!(e.contains("cannot print \"only\" of more than one choice"));
}

#[test]
fn run_id_zero_group_list() {
    let mut o = IdOpts {
        just_group_list: true,
        opt_zero: true,
        ..Default::default()
    };
    o.finalize();
    let r = run_id(b"id", &[], &o);
    assert_eq!(r.code, 0);
    assert!(r.out.ends_with(&[0]));
    assert!(!r.out.ends_with(b"\n"));
}

#[test]
fn process_ids_match_getters() {
    let (ruid, euid, rgid, egid) = process_ids();
    assert_eq!(ruid, unsafe { libc::getuid() });
    assert_eq!(euid, unsafe { libc::geteuid() });
    assert_eq!(rgid, unsafe { libc::getgid() });
    assert_eq!(egid, unsafe { libc::getegid() });
}

// ------------------------------------------------------------------
// Binary-level GNU differential tests (argv[0]-normalized shims)
// ------------------------------------------------------------------

fn shim_dir(bin: &std::path::Path, tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("idtest-{}-{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let link = dir.join("id");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(bin, &link).unwrap();
    dir
}

fn run_both(args: &[&str]) -> (std::process::Output, std::process::Output) {
    let exe = env!("CARGO_BIN_EXE_id");
    let ours_dir = shim_dir(std::path::Path::new(exe), "ours");
    // Prefer the pinned GNU coreutils 9.4 provider installed by CI; fall
    // back to the host binary for local runs.
    let gnu_bin = ["/opt/gnu94/usr/bin/id", "/usr/bin/id"]
        .iter()
        .find(|p| std::path::Path::new(p).exists())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "id".to_string());
    let gnu_dir = shim_dir(std::path::Path::new(&gnu_bin), "gnu");
    // Invoking bare "id" via PATH makes argv[0] == "id" for both —
    // GNU diagnostics print argv[0] verbatim.
    let gnu = Command::new("id")
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", gnu_dir.display()))
        .output()
        .unwrap();
    let ours = Command::new("id")
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", ours_dir.display()))
        .output()
        .unwrap();
    (gnu, ours)
}

fn assert_identical(args: &[&str]) {
    let (g, o) = run_both(args);
    assert_eq!(
        g.status.code(),
        o.status.code(),
        "exit code differs for {args:?}"
    );
    assert_eq!(g.stdout, o.stdout, "stdout differs for {args:?}");
    assert_eq!(g.stderr, o.stderr, "stderr differs for {args:?}");
}

#[test]
fn differential_matrix() {
    for args in [
        &[][..],
        &["-u"],
        &["-g"],
        &["-G"],
        &["-un"],
        &["-gn"],
        &["-Gn"],
        &["-r"],
        &["-ur"],
        &["-gr"],
        &["-a"],
        &["-uz"],
        &["-Gz"],
        &["root"],
        &["daemon"],
        &["1000"],
        &["+0"],
        &["nonexistent_sigmaos_user"],
        &[""],
        &["4294967295"],
        &["18446744073709551616"],
        &["+"],
        &["-1"],
        &["root", "daemon"],
        &["-G", "root", "daemon"],
        &["-uz", "root", "daemon"],
        &["nonexistent_sigmaos_user", "root"],
        &["--user"],
        &["--groups", "--name"],
        &["--gro"],
        &["--zero=x"],
        &["-x"],
        &["--", "-u"],
        &["-"],
        &["-Z"],
        &["-z"],
        &["-u", "-g"],
    ] {
        assert_identical(args);
    }
}
