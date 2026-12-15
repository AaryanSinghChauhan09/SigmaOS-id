// SPDX-License-Identifier: GPL-3.0-or-later
//! Faithful port of the GNU groups(1) core: group-list printing
//! (src/group-list.c print_group/print_group_list), gnulib
//! mgetgroups/getugroups/getgrouplist group enumeration, NSS
//! getpwnam/getpwuid/getgrgid lookups, and quotearg locale quoting
//! for diagnostics.
#![warn(missing_docs)]

use std::sync::OnceLock;

// ------------------------------------------------------------------
// Locale detection (gnulib gettext_quote / MB_CUR_MAX)
// ------------------------------------------------------------------

/// Whether the locale codeset is UTF-8 (single-byte locales get ''
/// quotes and per-byte isprint checks, like MB_CUR_MAX == 1).
pub fn is_utf8_locale() -> bool {
    static UTF8: OnceLock<bool> = OnceLock::new();
    *UTF8.get_or_init(|| {
        // SAFETY: one-time locale probe at first use.
        unsafe {
            libc::setlocale(libc::LC_ALL, b"\0".as_ptr() as *const libc::c_char);
            let cs = libc::nl_langinfo(libc::CODESET);
            if cs.is_null() {
                return false;
            }
            let v = std::ffi::CStr::from_ptr(cs).to_string_lossy();
            let u = v.to_ascii_uppercase();
            u.contains("UTF-8") || u.contains("UTF8")
        }
    })
}

fn unibyte_locale() -> bool {
    !is_utf8_locale()
}

// ------------------------------------------------------------------
// quotearg: faithful port of quotearg_buffer_restyled for the styles
// pathchk needs (shell_escape+colon, shell_escape_always, locale).
// ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum QStyle {
    /// Resolved shell_always_quoting_style (all shell styles resolve
    /// to this inside quotearg_buffer_restyled).
    ShellAlways,
    /// c_quoting_style (single-quote restyle).
    CQuote,
    /// locale_quoting_style.
    Locale,
}

struct QState {
    out: Vec<u8>,
    elide: bool,
    style: QStyle,
    escaping: bool,
    pending_shell_escape_end: bool,
    encountered_single_quote: bool,
    all_compat: bool,
    unibyte: bool,
    qtt_colon: bool,
}

impl QState {
    #[inline]
    fn store(&mut self, c: u8) {
        self.out.push(c);
    }

    /// START_ESC — Err means C `goto force_outer_quoting_style`.
    fn start_esc(&mut self) -> Result<(), ()> {
        if self.elide {
            return Err(());
        }
        self.escaping = true;
        if self.style == QStyle::ShellAlways && !self.pending_shell_escape_end {
            self.store(b'\'');
            self.store(b'$');
            self.store(b'\'');
            self.pending_shell_escape_end = true;
        }
        self.store(b'\\');
        Ok(())
    }

    /// END_ESC — runs before every store_c.
    fn end_esc(&mut self) {
        if self.pending_shell_escape_end && !self.escaping {
            self.store(b'\'');
            self.store(b'\'');
            self.pending_shell_escape_end = false;
        }
    }
}

/// UTF-8 quote marks for locale_quoting_style (gettext_quote fallback).
fn locale_quotes() -> (&'static [u8], &'static [u8]) {
    if is_utf8_locale() {
        ("\u{2018}".as_bytes(), "\u{2019}".as_bytes())
    } else {
        (b"'", b"'")
    }
}

/// scan one char / multibyte sequence: (length, printable)
fn scan_mb(arg: &[u8], i: usize, unibyte: bool) -> (usize, bool) {
    if unibyte {
        let c = arg[i];
        return (1, (0x20..=0x7e).contains(&c));
    }
    let rest = &arg[i..];
    match std::str::from_utf8(rest) {
        Ok(s) => {
            let ch = s.chars().next().unwrap();
            (ch.len_utf8(), is_c32print(ch))
        }
        Err(e) => {
            let v = e.valid_up_to();
            if v > 0 {
                let ch = std::str::from_utf8(&rest[..v])
                    .unwrap()
                    .chars()
                    .next()
                    .unwrap();
                (ch.len_utf8(), is_c32print(ch))
            } else {
                (1, false)
            }
        }
    }
}

extern "C" {
    /// POSIX iswprint(3); wint_t is u32 on Linux.
    fn iswprint(wc: u32) -> i32;
}

/// gnulib c32isprint on glibc/Linux resolves to the system iswprint(3)
/// under the (already set) locale.
fn is_c32print(ch: char) -> bool {
    // SAFETY: iswprint is always safe to call; the locale was set by
    // is_utf8_locale() before any multibyte scan.
    unsafe { iswprint(ch as u32) != 0 }
}

/// Result of one quotearg_buffer_restyled pass: output bytes plus the
/// state variables that persist across C's `goto process_input`
/// re-run (pending_shell_escape_end, encountered_single_quote,
/// all_c_and_shell_quote_compat are declared before the label in
/// coreutils 9.4's quotearg.c and therefore carry over).
#[derive(Default)]
pub struct QResult {
    out: Vec<u8>,
    pending_end: bool,
    all_compat: bool,
    encountered_sq: bool,
}

/// One pass of quotearg_buffer_restyled.
/// `pending0` seeds pending_shell_escape_end (nonzero only on the
/// C-faithful re-run after the single-quote scan pass).
/// Err(()) == C `goto force_outer_quoting_style`.
fn quotearg_pass(
    arg: &[u8],
    elide: bool,
    style: QStyle,
    qtt_colon: bool,
    pending0: bool,
) -> Result<QResult, ()> {
    let n = arg.len();
    let (left_quote, right_quote) = if style == QStyle::Locale {
        locale_quotes()
    } else {
        (&b"'"[..], &b"'"[..])
    };
    // quote_string: c/shell styles use "'" (shell) or "\"" (c);
    // locale uses right_quote.
    let quote_string: &[u8] = match style {
        QStyle::CQuote => b"\"",
        QStyle::Locale => right_quote,
        _ => b"'",
    };
    // is_shell: C `quoting_style == shell_always_quoting_style` after
    // style resolution — true for both ShellAlways and CQuote? No:
    // CQuote is the literal c_quoting_style, not shell_always.
    let is_shell = style == QStyle::ShellAlways;

    let mut q = QState {
        out: Vec::new(),
        elide,
        style,
        escaping: false,
        pending_shell_escape_end: pending0,
        encountered_single_quote: false,
        all_compat: true,
        unibyte: unibyte_locale(),
        qtt_colon,
    };

    // ---- style-resolution switch ----
    match style {
        QStyle::CQuote => {
            if !elide {
                q.store(b'"');
            }
        }
        QStyle::Locale => {
            if !elide {
                for &b in left_quote {
                    q.store(b);
                }
            }
        }
        QStyle::ShellAlways => {
            if !elide {
                q.store(b'\'');
            }
        }
    }

    let mut i = 0usize;
    while i < n {
        q.escaping = false;
        let mut is_right_quote = false;
        // backslash_escapes && style != shell_always && quote_string_len
        // && memeq(arg+i, quote_string)
        if style != QStyle::ShellAlways
            && !quote_string.is_empty()
            && arg[i..].starts_with(quote_string)
        {
            if elide {
                return Err(());
            }
            is_right_quote = true;
        }

        let c = arg[i];
        let mut compat = false;
        let mut esc: Option<u8> = None;
        let mut mb: Option<(usize, bool)> = None;
        let mut pre: Option<&'static [u8]> = None;

        match c {
            0 => {
                q.start_esc()?;
                if style != QStyle::ShellAlways && i + 1 < n && arg[i + 1].is_ascii_digit() {
                    q.store(b'0');
                    q.store(b'0');
                }
                // c = '0' → store_c stores '0' after the escape prefix
                q.end_esc();
                q.store(b'0');
                if !compat {
                    q.all_compat = false;
                }
                i += 1;
                continue;
            }
            b'?' => {
                // trigraph split only for c_quoting_style with
                // QA_SPLIT_TRIGRAPHS — never set for our callers.
                if is_shell && elide {
                    return Err(());
                }
            }
            0x07 => esc = Some(b'a'),
            0x08 => esc = Some(b'b'),
            0x0c => esc = Some(b'f'),
            b'\n' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b'n');
            }
            b'\r' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b'r');
            }
            b'\t' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b't');
            }
            0x0b => esc = Some(b'v'),
            b'\\' => {
                if is_shell {
                    if elide {
                        return Err(());
                    }
                    // goto store_c: raw backslash
                } else {
                    esc = Some(b'\\');
                }
            }
            b'{' | b'}' => {
                if n == 1 {
                    // isolated → falls into #/~ group → i==0 →
                    // space/special group
                    compat = true;
                    if is_shell && elide {
                        return Err(());
                    }
                }
            }
            b'#' | b'~' => {
                if i == 0 {
                    compat = true;
                    if is_shell && elide {
                        return Err(());
                    }
                }
            }
            b' ' => {
                compat = true;
                if is_shell && elide {
                    return Err(());
                }
            }
            b'!' | b'"' | b'$' | b'&' | b'(' | b')' | b'*' | b';' | b'<' | b'=' | b'>' | b'['
            | b'^' | b'`' | b'|' => {
                if is_shell && elide {
                    return Err(());
                }
            }
            b'\'' => {
                q.encountered_single_quote = true;
                compat = true;
                if is_shell {
                    if elide {
                        return Err(());
                    }
                    pre = Some(b"'\\'");
                    q.pending_shell_escape_end = false;
                }
            }
            b'%'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b'0'..=b'9'
            | b'A'..=b'Z'
            | b']'
            | b'_'
            | b'a'..=b'z'
            | b':' => {
                compat = true;
            }
            _ => {
                mb = Some(scan_mb(arg, i, q.unibyte));
            }
        }

        if let Some((m, printable)) = mb {
            compat = printable;
            if 1 < m || (!printable) {
                // multibyte sequence or unprintable unibyte char
                let ilim = i + m;
                let mut j = i;
                let mut cc = arg[j];
                loop {
                    if !printable {
                        q.start_esc()?;
                        q.store(b'0' + (cc >> 6));
                        q.store(b'0' + ((cc >> 3) & 7));
                        cc = b'0' + (cc & 7);
                    } else if is_right_quote {
                        q.store(b'\\');
                        is_right_quote = false;
                    }
                    if ilim <= j + 1 {
                        break;
                    }
                    q.end_esc();
                    q.store(cc);
                    j += 1;
                    cc = arg[j];
                }
                q.end_esc();
                q.store(cc);
                if !compat {
                    q.all_compat = false;
                }
                i = j + 1;
                continue;
            }
        }

        // quote_these_too escape: consulted when
        // ((backslash_escapes && style != shell_always) || elide)
        // && quote_these_too && bit(c).  backslash_escapes and
        // quote_string_len are always true for our styles; only ':'
        // is ever flagged.
        if !is_right_quote && (!is_shell || elide) && q.qtt_colon && c == b':' {
            q.start_esc()?;
            q.end_esc();
            q.store(b':');
            if !compat {
                q.all_compat = false;
            }
            i += 1;
            continue;
        }

        if let Some(p) = pre {
            for &b in p {
                q.store(b);
            }
        }
        if esc.is_some() {
            q.start_esc()?;
        }
        q.end_esc();
        q.store(esc.unwrap_or(c));
        if !compat {
            q.all_compat = false;
        }
        i += 1;
    }

    if q.out.is_empty() && is_shell && elide {
        return Err(());
    }

    // closing quote_string
    if !elide {
        for &b in quote_string {
            q.store(b);
        }
    }
    Ok(QResult {
        out: q.out,
        pending_end: q.pending_shell_escape_end,
        all_compat: q.all_compat,
        encountered_sq: q.encountered_single_quote,
    })
}

/// Non-elide shell_always pass with the C-faithful single-quote
/// handling: a scan pass detects whether every character is compatible
/// with both C and shell quoting; if so the result is restyled to
/// c_quoting_style, otherwise the pass re-runs with
/// pending_shell_escape_end carried over from the scan.
fn quotearg_shell_full(arg: &[u8], qtt_colon: bool) -> Vec<u8> {
    let r = quotearg_pass(arg, false, QStyle::ShellAlways, qtt_colon, false).unwrap_or_default();
    if !r.encountered_sq {
        return r.out;
    }
    if r.all_compat {
        return quotearg_pass(arg, false, QStyle::CQuote, qtt_colon, false)
            .map(|x| x.out)
            .unwrap_or_default();
    }
    quotearg_pass(arg, false, QStyle::ShellAlways, qtt_colon, r.pending_end)
        .map(|x| x.out)
        .unwrap_or_default()
}

/// quotef(): shell-escape quoting with ':' in quote_these_too.
/// Used for file-name diagnostics (coreutils quotef).
pub fn quotef(name: &[u8]) -> Vec<u8> {
    match quotearg_pass(name, true, QStyle::ShellAlways, true, false) {
        Ok(v) => v.out,
        Err(()) => quotearg_shell_full(name, false),
    }
}

/// quoteaf(): shell_escape_always_quoting_style — always '…' quoted,
/// restyled to "…" when a single quote is the only problem.
pub fn quoteaf(name: &[u8]) -> Vec<u8> {
    quotearg_shell_full(name, false)
}

/// quote(): locale_quoting_style — always quoted, C-style escapes.
pub fn quote_locale(name: &[u8]) -> Vec<u8> {
    quotearg_pass(name, false, QStyle::Locale, false, false)
        .map(|x| x.out)
        .unwrap_or_default()
}
/// Mirrors gnulib `emit_ancillary_info`: returns true when the
/// effective LC_MESSAGES locale name starts with "en_" (English
/// locales suppress the --help translation-bugs line). Applies
/// `setlocale(LC_ALL, "")` first, like `initialize_main`.
pub fn lc_messages_is_en() -> bool {
    // SAFETY: setlocale with valid category and ""/NULL pointers is
    // always safe; the returned pointer is a static C string.
    unsafe {
        libc::setlocale(libc::LC_ALL, b"\0".as_ptr().cast());
        let p = libc::setlocale(libc::LC_MESSAGES, std::ptr::null());
        if p.is_null() {
            return false;
        }
        std::ffi::CStr::from_ptr(p).to_bytes().starts_with(b"en_")
    }
}

use std::ffi::CStr;

fn errno() -> i32 {
    // SAFETY: __errno_location is always available on Linux/glibc.
    unsafe { *libc::__errno_location() }
}

/// strerror(3) text for `errno`, matching error(3) output.
pub fn errno_str(e: i32) -> Vec<u8> {
    // SAFETY: strerror returns a pointer to a static C string.
    unsafe {
        let p = libc::strerror(e);
        if p.is_null() {
            Vec::new()
        } else {
            CStr::from_ptr(p).to_bytes().to_vec()
        }
    }
}

fn c_str(bytes: &[u8]) -> std::ffi::CString {
    std::ffi::CString::new(bytes).expect("argv strings cannot contain NUL")
}

/// Copy a possibly-null C string into owned bytes.
#[allow(dead_code)]
unsafe fn cstr_bytes(p: *const libc::c_char) -> Option<Vec<u8>> {
    if p.is_null() {
        None
    } else {
        Some(CStr::from_ptr(p).to_bytes().to_vec())
    }
}

// ------------------------------------------------------------------
// id(1) — NSS lookups, userspec parsing, group enumeration
// (ports of lib/userspec.c parse_user_spec with gid==NULL,
//  lib/mgetgroups.c, src/group-list.c, src/id.c)
// ------------------------------------------------------------------

/// passwd entry as owned bytes (NSS names need not be UTF-8).
#[derive(Clone)]
pub struct Passwd {
    /// pw_name
    pub name: Vec<u8>,
    /// pw_uid
    pub uid: u32,
    /// pw_gid
    pub gid: u32,
}

fn c_string_lossy(p: *const libc::c_char) -> Option<Vec<u8>> {
    if p.is_null() {
        None
    } else {
        // SAFETY: NSS-returned pointers are valid NUL-terminated strings.
        Some(unsafe { CStr::from_ptr(p) }.to_bytes().to_vec())
    }
}

/// getpwnam(3): passwd entry for `name`, or None.
pub fn getpwnam(name: &[u8]) -> Option<Passwd> {
    let c = c_str(name);
    // SAFETY: getpwnam returns a pointer to static storage or null.
    let p = unsafe { libc::getpwnam(c.as_ptr()) };
    if p.is_null() {
        return None;
    }
    // SAFETY: non-null passwd pointer from NSS.
    let pw = unsafe { &*p };
    Some(Passwd {
        name: c_string_lossy(pw.pw_name).unwrap_or_default(),
        uid: pw.pw_uid,
        gid: pw.pw_gid,
    })
}

/// getpwuid(3): passwd entry for `uid`, or None.
pub fn getpwuid(uid: u32) -> Option<Passwd> {
    // SAFETY: getpwuid returns a pointer to static storage or null.
    let p = unsafe { libc::getpwuid(uid) };
    if p.is_null() {
        return None;
    }
    // SAFETY: non-null passwd pointer from NSS.
    let pw = unsafe { &*p };
    Some(Passwd {
        name: c_string_lossy(pw.pw_name).unwrap_or_default(),
        uid: pw.pw_uid,
        gid: pw.pw_gid,
    })
}

/// getgrnam(3): gid for `name`, or None.
pub fn getgrnam(name: &[u8]) -> Option<u32> {
    let c = c_str(name);
    // SAFETY: getgrnam returns a pointer to static storage or null.
    let p = unsafe { libc::getgrnam(c.as_ptr()) };
    if p.is_null() {
        None
    } else {
        // SAFETY: non-null group pointer.
        Some(unsafe { (*p).gr_gid })
    }
}

/// getgrgid(3): group name for `gid`, or None.
pub fn getgrgid(gid: u32) -> Option<Vec<u8>> {
    // SAFETY: getgrgid returns a pointer to static storage or null.
    let p = unsafe { libc::getgrgid(gid) };
    if p.is_null() {
        None
    } else {
        // SAFETY: non-null group pointer.
        c_string_lossy(unsafe { (*p).gr_name })
    }
}

/// (getuid, geteuid, getgid, getegid) — cannot fail on Linux.
pub fn process_ids() -> (u32, u32, u32, u32) {
    // SAFETY: plain id syscalls.
    unsafe {
        (
            libc::getuid(),
            libc::geteuid(),
            libc::getgid(),
            libc::getegid(),
        )
    }
}

/// xstrtoul base-10 with "" suffixes: whole-string strtoul parse.
/// gnulib xstrtol clears errno before strtoul and strtoul sets
/// ERANGE on overflow — replicate both for the caller's errno.
/// Returns the value or None (covers LONGINT_OK failure and overflow).
fn xstrtoul10(s: &[u8]) -> Option<u64> {
    // SAFETY: __errno_location is always available on Linux/glibc.
    unsafe { *libc::__errno_location() = 0 };
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let start = i;
    let mut v: u128 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = v * 10 + (s[i] - b'0') as u128;
        if v > u64::MAX as u128 {
            // strtoul overflow: returns ULLONG_MAX, errno = ERANGE.
            // SAFETY: __errno_location is always available.
            unsafe { *libc::__errno_location() = libc::ERANGE };
            return None;
        }
        i += 1;
    }
    if i == start || i != s.len() {
        return None;
    }
    let v = v as u64;
    Some(if neg { 0u64.wrapping_sub(v) } else { v })
}

/// Error returned by parse_user_spec — C's "invalid user" string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidUser;

/// parse_user_spec(spec, &uid, NULL, &name, NULL) — the gid==NULL
/// path of lib/userspec.c: the entire spec is a user designator.
/// Returns Err(InvalidUser) on "invalid user"; Ok(Some(name)) when the spec
/// resolved through getpwnam (name == spec); Ok(None) for the
/// numeric-id and empty-spec paths (pw_name stays NULL).
pub fn parse_user_spec(spec: &[u8], uid: &mut u32) -> Result<Option<Vec<u8>>, InvalidUser> {
    // separator == NULL: u = whole spec when *spec != 0.
    if spec.is_empty() {
        return Ok(None); // u == NULL: success, *username = NULL
    }
    // '+' prefix skips the name lookup entirely.
    let pwd = if spec[0] == b'+' {
        None
    } else {
        getpwnam(spec)
    };
    match pwd {
        Some(p) => {
            *uid = p.uid;
            Ok(Some(spec.to_vec()))
        }
        None => {
            // username output param is shadowed to NULL on this path.
            // use_login_group requires a separator — impossible here.
            match xstrtoul10(spec) {
                // tmp <= MAXUID && (uid_t)tmp != (uid_t)-1
                Some(tmp) if tmp < u32::MAX as u64 => {
                    *uid = tmp as u32;
                    Ok(None)
                }
                _ => Err(InvalidUser),
            }
        }
    }
}

/// getgroups(2) supplementary list with `gid` prepended and the C
/// pairwise-dedup pass (mgetgroups, username == NULL).
fn mgetgroups_self(gid: u32) -> Result<Vec<u32>, i32> {
    // SAFETY: getgroups with NULL buf returns the count.
    let ng = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if ng < 0 {
        let e = errno();
        if e == libc::ENOSYS {
            return if gid != u32::MAX {
                Ok(vec![gid])
            } else {
                Ok(Vec::new())
            };
        }
        return Err(e);
    }
    let mut max_n = ng as usize;
    if max_n == 0 || gid != u32::MAX {
        max_n += 1;
    }
    let mut g: Vec<libc::gid_t> = vec![0; max_n];
    let n = if gid != u32::MAX {
        // SAFETY: buffer sized per the count above.
        let r = unsafe { libc::getgroups((max_n - 1) as libc::c_int, g[1..].as_mut_ptr()) };
        if r < 0 {
            return Err(errno());
        }
        g[0] = gid;
        r as usize + 1
    } else {
        // SAFETY: buffer sized to the earlier count.
        let r = unsafe { libc::getgroups(max_n as libc::c_int, g.as_mut_ptr()) };
        if r < 0 {
            return Err(errno());
        }
        r as usize
    };
    let mut groups = g[..n].to_vec();
    if groups.len() > 1 {
        let first = groups[0];
        let mut out: Vec<libc::gid_t> = vec![groups[0]];
        for &x in &groups[1..] {
            if x == first || x == *out.last().unwrap() {
                continue;
            }
            out.push(x);
        }
        groups = out;
    }
    Ok(groups)
}

/// getgrouplist(3) wrapper with buffer growth (mgetgroups,
/// username != NULL, HAVE_GETGROUPLIST branch).
fn mgetgroups_user(name: &[u8], gid: u32) -> Result<Vec<u32>, i32> {
    let cname = c_str(name);
    let mut max_n: libc::c_int = 10; // N_GROUPS_INIT
    let mut g: Vec<libc::gid_t> = vec![0; max_n as usize];
    loop {
        let last_max = max_n;
        // SAFETY: `g` has max_n gid_t slots; getgrouplist updates
        // max_n to the required count.
        let ng = unsafe { libc::getgrouplist(cname.as_ptr(), gid, g.as_mut_ptr(), &mut max_n) };
        if ng < 0 && last_max == max_n {
            max_n *= 2;
        }
        if max_n < 0 {
            return Err(libc::ENOMEM);
        }
        if ng >= 0 {
            g.truncate(max_n as usize);
            return Ok(g);
        }
        g = vec![0; max_n as usize];
    }
}

/// xgetgroups(username, gid): username None → self supplementary
/// groups; Some(name) → group-database membership.
fn xgetgroups(username: Option<&[u8]>, gid: u32) -> Result<Vec<u32>, i32> {
    match username {
        Some(n) => mgetgroups_user(n, gid),
        None => mgetgroups_self(gid),
    }
}

/// SELinux enabled iff /sys/fs/selinux exists (gnulib
/// is_selinux_enabled stats the path — the ENOENT side effect is
/// observable via id's "%s: no such user" diagnostics).
pub fn selinux_enabled() -> bool {
    let p = c_str(b"/sys/fs/selinux");
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: stat on a valid path buffer; st is writable.
    unsafe { libc::stat(p.as_ptr(), &mut st) == 0 }
}

/// getcon(3) equivalent: read /proc/self/attr/current, strip the
/// trailing newline. Returns None when unavailable.
fn getcon() -> Option<Vec<u8>> {
    let data = std::fs::read("/proc/self/attr/current").ok()?;
    let mut v = data;
    while matches!(v.last(), Some(b'\n') | Some(b'\0')) {
        v.pop();
    }
    Some(v)
}

/// Option flags after getopt_long parsing (src/id.c globals).
#[derive(Default, Clone, Copy)]
pub struct IdOpts {
    /// -u / --user
    pub just_user: bool,
    /// -g / --group
    pub just_group: bool,
    /// -G / --groups
    pub just_group_list: bool,
    /// -Z / --context
    pub just_context: bool,
    /// -r / --real
    pub use_real: bool,
    /// -n / --name
    pub use_name: bool,
    /// -z / --zero
    pub opt_zero: bool,
    /// no -u/-g/-G/-Z at all
    pub default_format: bool,
    /// more than one USER operand
    pub multiple_users: bool,
}

impl IdOpts {
    /// Recompute default_format like main() does.
    pub fn finalize(&mut self) {
        self.default_format =
            !(self.just_user || self.just_group || self.just_group_list || self.just_context);
    }
}

/// Result of one id run: stdout bytes, stderr bytes, exit status.
pub struct IdResult {
    /// stdout
    pub out: Vec<u8>,
    /// stderr
    pub err: Vec<u8>,
    /// process exit code
    pub code: i32,
}

/// error(3)-style diagnostic: "prog: msg[: strerror(errno)]\n".
fn diag(err: &mut Vec<u8>, prog: &[u8], errnum: i32, msg: &[u8]) {
    err.extend_from_slice(prog);
    err.extend_from_slice(b": ");
    err.extend_from_slice(msg);
    if errnum != 0 {
        err.extend_from_slice(b": ");
        err.extend_from_slice(&errno_str(errnum));
    }
    err.push(b'\n');
}

/// print_group(gid, use_name) — appends name-or-number to `out`;
/// on failed name lookup appends the diagnostic and clears ok.
fn print_group(
    out: &mut Vec<u8>,
    err: &mut Vec<u8>,
    prog: &[u8],
    ok: &mut bool,
    gid: u32,
    use_name: bool,
) {
    if use_name {
        match getgrgid(gid) {
            Some(name) => out.extend_from_slice(&name),
            None => {
                let mut m = b"cannot find name for group ID ".to_vec();
                m.extend_from_slice(gid.to_string().as_bytes());
                diag(err, prog, 0, &m);
                *ok = false;
                out.extend_from_slice(gid.to_string().as_bytes());
            }
        }
    } else {
        out.extend_from_slice(gid.to_string().as_bytes());
    }
}

/// print_group_list(username, ruid, rgid, egid, use_name, delim) —
/// faithful to src/group-list.c; returns C `ok`.
#[allow(clippy::too_many_arguments)]
fn print_group_list(
    out: &mut Vec<u8>,
    err: &mut Vec<u8>,
    prog: &[u8],
    username: Option<&[u8]>,
    ruid: u32,
    rgid: u32,
    egid: u32,
    use_name: bool,
    delim: u8,
) -> bool {
    let mut ok = true;
    let mut pwd_gid = None;
    if username.is_some() {
        match getpwuid(ruid) {
            Some(p) => pwd_gid = Some(p.gid),
            None => ok = false,
        }
    }
    print_group(out, err, prog, &mut ok, rgid, use_name);
    if egid != rgid {
        out.push(delim);
        print_group(out, err, prog, &mut ok, egid, use_name);
    }
    let gid_arg = pwd_gid.unwrap_or(egid);
    match xgetgroups(username, gid_arg) {
        Err(e) => {
            match username {
                Some(n) => {
                    let mut m = b"failed to get groups for user ".to_vec();
                    m.extend_from_slice(&quote_locale(n));
                    m.extend_from_slice(b": ");
                    m.extend_from_slice(&errno_str(e));
                    diag(err, prog, 0, &m);
                }
                None => {
                    let mut m = b"failed to get groups for the current process: ".to_vec();
                    m.extend_from_slice(&errno_str(e));
                    diag(err, prog, 0, &m);
                }
            }
            return false;
        }
        Ok(groups) => {
            for g in groups {
                if g != rgid && g != egid {
                    out.push(delim);
                    print_group(out, err, prog, &mut ok, g, use_name);
                }
            }
        }
    }
    ok
}

/// print_user(uid) — name or number per use_name.
fn print_user(
    out: &mut Vec<u8>,
    err: &mut Vec<u8>,
    prog: &[u8],
    ok: &mut bool,
    uid: u32,
    use_name: bool,
) {
    let mut name = None;
    if use_name {
        match getpwuid(uid) {
            Some(p) => name = Some(p.name),
            None => {
                let mut m = b"cannot find name for user ID ".to_vec();
                m.extend_from_slice(uid.to_string().as_bytes());
                diag(err, prog, 0, &m);
                *ok = false;
            }
        }
    }
    match name {
        Some(n) => out.extend_from_slice(&n),
        None => out.extend_from_slice(uid.to_string().as_bytes()),
    }
}

/// print_full_info(username) — faithful to src/id.c.
#[allow(clippy::too_many_arguments)]
fn print_full_info(
    out: &mut Vec<u8>,
    err: &mut Vec<u8>,
    prog: &[u8],
    ok: &mut bool,
    username: Option<&[u8]>,
    ruid: u32,
    euid: u32,
    rgid: u32,
    egid: u32,
    context: &Option<Vec<u8>>,
) {
    out.extend_from_slice(b"uid=");
    out.extend_from_slice(ruid.to_string().as_bytes());
    let pwd1 = getpwuid(ruid);
    if let Some(p) = &pwd1 {
        out.push(b'(');
        out.extend_from_slice(&p.name);
        out.push(b')');
    }
    out.extend_from_slice(b" gid=");
    out.extend_from_slice(rgid.to_string().as_bytes());
    if let Some(g) = getgrgid(rgid) {
        out.push(b'(');
        out.extend_from_slice(&g);
        out.push(b')');
    }
    // C `pwd` is reassigned by the euid lookup — track its gid.
    let mut pwd_gid = pwd1.as_ref().map(|p| p.gid);
    if euid != ruid {
        out.extend_from_slice(b" euid=");
        out.extend_from_slice(euid.to_string().as_bytes());
        let p2 = getpwuid(euid);
        if let Some(p) = &p2 {
            out.push(b'(');
            out.extend_from_slice(&p.name);
            out.push(b')');
        }
        pwd_gid = p2.map(|p| p.gid);
    }
    if egid != rgid {
        out.extend_from_slice(b" egid=");
        out.extend_from_slice(egid.to_string().as_bytes());
        if let Some(g) = getgrgid(egid) {
            out.push(b'(');
            out.extend_from_slice(&g);
            out.push(b')');
        }
    }
    let primary_group = match username {
        Some(_) => pwd_gid.unwrap_or(u32::MAX),
        None => egid,
    };
    match xgetgroups(username, primary_group) {
        Err(e) => {
            match username {
                Some(n) => {
                    let mut m = b"failed to get groups for user ".to_vec();
                    m.extend_from_slice(&quote_locale(n));
                    m.extend_from_slice(b": ");
                    m.extend_from_slice(&errno_str(e));
                    diag(err, prog, e, &m);
                }
                None => {
                    let m = b"failed to get groups for the current process".to_vec();
                    diag(err, prog, e, &m);
                }
            }
            *ok = false;
            return;
        }
        Ok(groups) => {
            if !groups.is_empty() {
                out.extend_from_slice(b" groups=");
            }
            for (i, g) in groups.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.extend_from_slice(g.to_string().as_bytes());
                if let Some(name) = getgrgid(*g) {
                    out.push(b'(');
                    out.extend_from_slice(&name);
                    out.push(b')');
                }
            }
        }
    }
    if let Some(c) = context {
        out.extend_from_slice(b" context=");
        out.extend_from_slice(c);
    }
}

/// print_stuff(pw_name) — per-format dispatch + record terminator.
#[allow(clippy::too_many_arguments)]
fn print_stuff(
    out: &mut Vec<u8>,
    err: &mut Vec<u8>,
    prog: &[u8],
    ok: &mut bool,
    pw_name: Option<&[u8]>,
    o: &IdOpts,
    ruid: u32,
    euid: u32,
    rgid: u32,
    egid: u32,
    context: &Option<Vec<u8>>,
) {
    if o.just_user {
        print_user(
            out,
            err,
            prog,
            ok,
            if o.use_real { ruid } else { euid },
            o.use_name,
        );
    } else if o.just_group {
        let mut gok = true;
        print_group(
            out,
            err,
            prog,
            &mut gok,
            if o.use_real { rgid } else { egid },
            o.use_name,
        );
        *ok &= gok;
    } else if o.just_group_list {
        *ok &= print_group_list(
            out,
            err,
            prog,
            pw_name,
            ruid,
            rgid,
            egid,
            o.use_name,
            if o.opt_zero { 0 } else { b' ' },
        );
    } else if o.just_context {
        if let Some(c) = context {
            out.extend_from_slice(c);
        }
    } else {
        print_full_info(out, err, prog, ok, pw_name, ruid, euid, rgid, egid, context);
    }
    if o.opt_zero && o.just_group_list && o.multiple_users {
        out.push(0);
        out.push(0);
    } else {
        out.push(if o.opt_zero { 0 } else { b'\n' });
    }
}

/// Run id after option parsing: the n_ids checks, context fetch,
/// and per-USER/self processing of main(). `specs` are the USER
/// operands (empty when none). `prog` is argv[0] verbatim.
pub fn run_id(prog: &[u8], specs: &[Vec<u8>], o: &IdOpts) -> IdResult {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut ok = true;
    let n_ids = specs.len();

    // main() probes is_selinux_enabled()/is_smack_enabled() before
    // getopt; the stat leaves errno=ENOENT which later surfaces in
    // the "%s: no such user" diagnostic for empty specs.
    let _ = selinux_enabled();

    // Pre-check failures exit immediately (error(EXIT_FAILURE,...)).
    let fatal = |msg: &[u8]| IdResult {
        out: Vec::new(),
        err: {
            let mut e = Vec::new();
            diag(&mut e, prog, 0, msg);
            e
        },
        code: 1,
    };
    if n_ids > 0 && o.just_context {
        return fatal(b"cannot print security context when user specified");
    }
    if (o.just_user as u8 + o.just_group as u8 + o.just_group_list as u8 + o.just_context as u8) > 1
    {
        return fatal(b"cannot print \"only\" of more than one choice");
    }
    if o.default_format && (o.use_real || o.use_name) {
        return fatal(b"cannot print only names or real IDs in default format");
    }
    if o.default_format && o.opt_zero {
        return fatal(b"option --zero not permitted in default format");
    }

    // Context fetch: only when no USER and (just_context or default
    // format without POSIXLY_CORRECT). -Z already exited above on
    // non-SELinux kernels; on SELinux kernels getcon may still fail.
    let mut context: Option<Vec<u8>> = None;
    let posix = std::env::var_os("POSIXLY_CORRECT").is_some();
    if n_ids == 0 && (o.just_context || (o.default_format && !posix)) && selinux_enabled() {
        context = getcon();
        if o.just_context && context.is_none() {
            return fatal(b"can't get process context");
        }
    }

    if n_ids >= 1 {
        let mut oo = *o;
        oo.multiple_users = n_ids > 1;
        for spec in specs {
            let mut pw_name: Option<Vec<u8>> = None;
            let mut pwd: Option<Passwd> = None;
            if !spec.is_empty() {
                // euid is threaded through parse_user_spec like the
                // C static; its prior value only matters on failure.
                let mut euid = 0u32;
                if let Ok(name) = parse_user_spec(spec, &mut euid) {
                    pw_name = name;
                    pwd = match &pw_name {
                        Some(n) => getpwnam(n),
                        None => getpwuid(euid),
                    };
                }
            }
            match pwd {
                None => {
                    // errno at this point mirrors C: whatever the last
                    // NSS/parse call left behind.
                    let e = errno();
                    let mut m = quote_locale(spec);
                    m.extend_from_slice(b": no such user");
                    diag(&mut err, prog, e, &m);
                    ok = false;
                }
                Some(p) => {
                    let name = match pw_name {
                        Some(n) => n,
                        None => p.name.clone(),
                        // C: if (!pw_name) pw_name = xstrdup(pwd->pw_name)
                    };
                    print_stuff(
                        &mut out,
                        &mut err,
                        prog,
                        &mut ok,
                        Some(&name),
                        &oo,
                        p.uid,
                        p.uid,
                        p.gid,
                        p.gid,
                        &context,
                    );
                }
            }
        }
    } else {
        let (ruid, euid, rgid, egid) = process_ids();
        print_stuff(
            &mut out, &mut err, prog, &mut ok, None, o, ruid, euid, rgid, egid, &context,
        );
    }

    IdResult {
        out,
        err,
        code: if ok { 0 } else { 1 },
    }
}
