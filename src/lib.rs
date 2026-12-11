//! id — print real/effective user and group IDs.
#![forbid(unsafe_code)]

use std::fs;
use std::io;

#[derive(Debug, Default, Clone)]
pub struct Ids {
    pub ruid: u32,
    pub euid: u32,
    pub suid: u32,
    pub rgid: u32,
    pub egid: u32,
    pub sgid: u32,
    pub groups: Vec<u32>,
}

/// Read Uid/Gid/Groups from /proc/self/status.
pub fn self_ids() -> io::Result<Ids> {
    let status = fs::read_to_string("/proc/self/status")?;
    let mut ids = Ids::default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let v: Vec<u32> = rest
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect();
            if v.len() >= 3 {
                ids.ruid = v[0];
                ids.euid = v[1];
                ids.suid = v[2];
            }
        } else if let Some(rest) = line.strip_prefix("Gid:") {
            let v: Vec<u32> = rest
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect();
            if v.len() >= 3 {
                ids.rgid = v[0];
                ids.egid = v[1];
                ids.sgid = v[2];
            }
        } else if let Some(rest) = line.strip_prefix("Groups:") {
            ids.groups = rest
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect();
        }
    }
    Ok(ids)
}

pub fn user_name(uid: u32) -> Option<String> {
    let pw = fs::read_to_string("/etc/passwd").ok()?;
    for line in pw.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() >= 3 && f[2].parse::<u32>().ok() == Some(uid) {
            return Some(f[0].to_string());
        }
    }
    None
}

pub fn group_name(gid: u32) -> Option<String> {
    let g = fs::read_to_string("/etc/group").ok()?;
    for line in g.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() >= 3 && f[2].parse::<u32>().ok() == Some(gid) {
            return Some(f[0].to_string());
        }
    }
    None
}

fn fmt_id(id: u32, name: Option<String>, names: bool) -> String {
    if names {
        name.unwrap_or_else(|| id.to_string())
    } else {
        id.to_string()
    }
}

/// Options for id output.
#[derive(Debug, Default)]
pub struct IdOpts {
    pub user: bool,
    pub group: bool,
    pub groups_all: bool,
    pub names: bool,
    pub real: bool,
    pub context: bool,
}

/// Render id output for the current process or a named user.
pub fn render(opts: &IdOpts, target_user: Option<&str>) -> io::Result<String> {
    let (ruid, euid, rgid, egid, all_groups, name_hint) = match target_user {
        Some(u) => {
            let pw = fs::read_to_string("/etc/passwd")?;
            let mut found = None;
            for line in pw.lines() {
                let f: Vec<&str> = line.split(':').collect();
                if f.len() >= 4 && f[0] == u {
                    found = Some((
                        f[2].parse::<u32>().unwrap_or(0),
                        f[3].parse::<u32>().unwrap_or(0),
                    ));
                    break;
                }
            }
            let (u2, g2) =
                found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such user"))?;
            let mut gs = vec![g2];
            if let Ok(grp) = fs::read_to_string("/etc/group") {
                for line in grp.lines() {
                    let f: Vec<&str> = line.split(':').collect();
                    if f.len() >= 4 && f[3].split(',').any(|m| m == u) {
                        let gid: u32 = f[2].parse().unwrap_or(0);
                        if !gs.contains(&gid) {
                            gs.push(gid);
                        }
                    }
                }
            }
            (u2, u2, g2, g2, gs, Some(u.to_string()))
        }
        None => {
            let ids = self_ids()?;
            // egid first, then supplementary gids in kernel order, deduped.
            let mut gs = vec![ids.egid];
            for g in ids.groups {
                if !gs.contains(&g) {
                    gs.push(g);
                }
            }
            (
                ids.ruid,
                ids.euid,
                ids.rgid,
                ids.egid,
                gs,
                user_name(ids.euid),
            )
        }
    };

    let uid = if opts.real { ruid } else { euid };
    let gid = if opts.real { rgid } else { egid };

    if opts.context {
        return Ok(String::new());
    }
    if opts.user {
        return Ok(fmt_id(uid, name_hint, opts.names));
    }
    if opts.group {
        let n = if opts.names { group_name(gid) } else { None };
        return Ok(fmt_id(gid, n, opts.names));
    }
    if opts.groups_all {
        let vals: Vec<String> = all_groups
            .iter()
            .map(|&g| {
                if opts.names {
                    group_name(g).unwrap_or_else(|| g.to_string())
                } else {
                    g.to_string()
                }
            })
            .collect();
        return Ok(vals.join(" "));
    }
    // default full format — names always in parens (GNU/Linux behaviour)
    let mut s = format!(
        "uid={}({}) gid={}({})",
        uid,
        name_hint.unwrap_or_else(|| uid.to_string()),
        gid,
        group_name(gid).unwrap_or_else(|| gid.to_string())
    );
    let gnames: Vec<String> = all_groups
        .iter()
        .map(|&g| format!("{}({})", g, group_name(g).unwrap_or_else(|| g.to_string())))
        .collect();
    if !gnames.is_empty() {
        s.push_str(&format!(" groups={}", gnames.join(",")));
    }
    Ok(s)
}
