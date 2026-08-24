//! Candidate sources: everything the system actually knows about.
//! PATH executables, builtins, shell history, filesystem entries, ssh hosts,
//! plus cached output of dynamic provider commands (docker ps, git branch...).

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const BUILTINS: &[&str] = &[
    "cd", "echo", "exit", "export", "alias", "unalias", "source", "set", "unset", "history",
    "jobs", "fg", "bg", "kill", "wait", "read", "type", "which", "eval", "exec", "pushd", "popd",
    "dirs", "umask", "ulimit", "test", "printf", "true", "false", "time", "hash", "help",
];

pub fn home() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/"))
}

pub fn expand_tilde(s: &str) -> String {
    if s == "~" {
        return home().display().to_string();
    }
    if let Some(r) = s.strip_prefix("~/") {
        return home().join(r).display().to_string();
    }
    s.to_string()
}

fn cache_dir() -> PathBuf {
    std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home().join(".cache"))
        .join("intent")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Tiny FNV-1a, for cache keys.
pub fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Read lines from cache file `key` if younger than `ttl` secs, else regenerate.
pub fn cached_lines(key: &str, ttl: u64, gen: impl FnOnce() -> Vec<String>) -> Vec<String> {
    let path = cache_dir().join(key);
    if let Ok(s) = fs::read_to_string(&path) {
        let mut it = s.lines();
        if let Some(ts) = it.next().and_then(|t| t.parse::<u64>().ok()) {
            if now_secs().saturating_sub(ts) < ttl {
                return it.map(str::to_string).collect();
            }
        }
    }
    let lines = gen();
    let _ = fs::create_dir_all(cache_dir());
    let mut body = now_secs().to_string();
    for l in &lines {
        body.push('\n');
        body.push_str(l);
    }
    let _ = fs::write(&path, body);
    lines
}

/// All executable names on PATH plus shell builtins (cached).
pub fn commands() -> Vec<String> {
    let path = std::env::var("PATH").unwrap_or_default();
    let key = format!("cmds_{:x}", hash_str(&path));
    cached_lines(&key, 120, || scan_path(&path))
}

fn scan_path(path: &str) -> Vec<String> {
    use std::collections::BTreeSet;
    let mut set = BTreeSet::new();
    for dir in path.split(':') {
        if dir.is_empty() {
            continue;
        }
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                // executables only: regular file (following symlinks) with +x
                let Ok(md) = fs::metadata(e.path()) else {
                    continue;
                };
                if !md.is_file() {
                    continue;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if md.permissions().mode() & 0o111 == 0 {
                        continue;
                    }
                }
                if let Ok(name) = e.file_name().into_string() {
                    set.insert(name);
                }
            }
        }
    }
    for b in BUILTINS {
        set.insert((*b).to_string());
    }
    set.into_iter().collect()
}

/// Frequency prior for command words, derived from recent shell history.
pub fn history_freq() -> HashMap<String, f64> {
    let mut freq: HashMap<String, u32> = HashMap::new();
    for line in history_lines(4000) {
        if let Some(w) = line.split_whitespace().next() {
            *freq.entry(w.to_string()).or_insert(0) += 1;
        }
    }
    freq.into_iter()
        .map(|(k, v)| (k, ((1.0 + v as f64).ln() * 0.12).min(0.45)))
        .collect()
}

/// Recent history lines from intent's own history plus zsh/bash/fish.
pub fn history_lines(max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let files = [
        home().join(".bash_history"),
        home().join(".zsh_history"),
        home().join(".local/share/fish/fish_history"),
        home().join(".local/share/intent/history"),
    ];
    for p in files {
        out.extend(read_tail_lines(&p, max));
    }
    out
}

fn read_tail_lines(p: &Path, max: usize) -> Vec<String> {
    let Ok(mut f) = fs::File::open(p) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let cap = 256 * 1024u64;
    if len > cap {
        use std::io::Seek;
        let _ = f.seek(std::io::SeekFrom::Start(len - cap));
    }
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    let s = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = s.lines().filter_map(clean_history_line).collect();
    if lines.len() > max {
        lines.drain(..lines.len() - max);
    }
    lines
}

fn clean_history_line(l: &str) -> Option<String> {
    let l = l.trim();
    if l.is_empty() {
        return None;
    }
    // zsh extended history: ": 1700000000:0;cmd"
    let l = if l.starts_with(": ") {
        l.split_once(';').map(|(_, c)| c).unwrap_or("")
    } else if let Some(rest) = l.strip_prefix("- cmd: ") {
        rest // fish yaml-ish history
    } else if l.starts_with("  when:") || l.starts_with("- ") {
        ""
    } else {
        l
    };
    let l = l.trim();
    if l.is_empty() {
        None
    } else {
        Some(l.to_string())
    }
}

/// Names of entries in `dir` (undecorated). `dirs_only` filters to directories.
pub fn dir_entries(dir: &Path, dirs_only: bool) -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let is_dir = e
                .file_type()
                .map(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir()))
                .unwrap_or(false);
            if dirs_only && !is_dir {
                continue;
            }
            if let Ok(name) = e.file_name().into_string() {
                v.push(name);
            }
        }
    }
    v.sort();
    v
}

/// Segment-wise fuzzy correction of a filesystem path token:
/// "/bid/bas" -> "/bin/bash", "~/Dowloads/repot" -> "~/Downloads/report".
pub fn correct_path(token: &str, dirs_only: bool) -> Option<String> {
    if token.contains("://") || token.contains('$') || token.contains('*') || token.contains('?') {
        return None;
    }
    let (prefix, start_real, body) = if let Some(r) = token.strip_prefix("~/") {
        ("~/", home(), r)
    } else if let Some(r) = token.strip_prefix('/') {
        ("/", PathBuf::from("/"), r)
    } else {
        ("", std::env::current_dir().ok()?, token)
    };
    if body.is_empty() {
        return None;
    }
    let mut real = start_real;
    let segs: Vec<&str> = body.split('/').collect();
    let mut out: Vec<String> = Vec::new();
    let mut changed = false;
    let mut broken = false;
    for (i, seg) in segs.iter().enumerate() {
        let last = i + 1 == segs.len();
        if broken || seg.is_empty() || *seg == "." || *seg == ".." {
            out.push((*seg).to_string());
            if !broken {
                real.push(seg);
            }
            continue;
        }
        let joined = real.join(seg);
        if joined.exists() {
            out.push((*seg).to_string());
            real = joined;
            continue;
        }
        let want_dirs = !last || dirs_only;
        let entries = dir_entries(&real, want_dirs);
        let cands: Vec<crate::matcher::Candidate> = entries
            .into_iter()
            .map(crate::matcher::Candidate::new)
            .collect();
        let cap = if last { 1.8 } else { 2.6 };
        match crate::matcher::confident_best(seg, &cands, cap) {
            Some(fixed) => {
                real = real.join(&fixed);
                out.push(fixed);
                changed = true;
            }
            None => {
                out.push((*seg).to_string());
                broken = true;
            }
        }
    }
    if !changed {
        return None;
    }
    Some(format!("{}{}", prefix, out.join("/")))
}

/// Hosts from ~/.ssh/config and ~/.ssh/known_hosts (cached).
pub fn ssh_hosts() -> Vec<String> {
    cached_lines("ssh_hosts", 300, || {
        let mut v = std::collections::BTreeSet::new();
        if let Ok(s) = fs::read_to_string(home().join(".ssh/config")) {
            for line in s.lines() {
                let line = line.trim();
                let lower = line.to_lowercase();
                if lower.starts_with("host ") {
                    for h in line[5..].split_whitespace() {
                        if !h.contains('*') && !h.contains('?') {
                            v.insert(h.to_string());
                        }
                    }
                }
            }
        }
        if let Ok(s) = fs::read_to_string(home().join(".ssh/known_hosts")) {
            for line in s.lines() {
                if let Some(h) = line.split_whitespace().next() {
                    let h = h.split(',').next().unwrap_or("");
                    if !h.is_empty() && !h.starts_with('|') && !h.starts_with('[') {
                        v.insert(h.to_string());
                    }
                }
            }
        }
        v.into_iter().collect()
    })
}

/// Targets parsed out of ./Makefile, if any.
pub fn make_targets() -> Vec<String> {
    let Ok(s) = fs::read_to_string("Makefile") else {
        return Vec::new();
    };
    let mut v = Vec::new();
    for line in s.lines() {
        if !line.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            continue;
        }
        if let Some(idx) = line.find(':') {
            if line[idx..].starts_with(":=") || line[idx..].starts_with("::=") {
                continue;
            }
            let name = line[..idx].trim();
            if !name.is_empty()
                && !name.contains(' ')
                && !name.contains('$')
                && !name.starts_with('.')
            {
                v.push(name.to_string());
            }
        }
    }
    v
}

/// Run a provider command, returning stdout lines. Hard timeout, cached.
pub fn provider_cmd(key: &str, argv: &[&str], ttl: u64, timeout_ms: u64) -> Vec<String> {
    let argv_owned: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    provider_cmd_owned(key, &argv_owned, ttl, timeout_ms)
}

/// Owned-argv variant, used by user-defined spec providers.
pub fn provider_cmd_owned(key: &str, argv: &[String], ttl: u64, timeout_ms: u64) -> Vec<String> {
    if std::env::var_os("INTENT_NO_DYNAMIC").is_some() || argv.is_empty() {
        return Vec::new();
    }
    let argv_owned = argv.to_vec();
    cached_lines(key, ttl, move || run_with_timeout(&argv_owned, timeout_ms))
}

// ------------------------------------------------------------------ learning

/// Persistent per-user feedback on corrections. Keyed by (typed, fixed) pair:
/// reverted fixes are never repeated; repeatedly accepted fixes are trusted.
#[derive(Default)]
pub struct Learn {
    /// (typed, fixed) -> (accepts, reverts)
    pub map: HashMap<(String, String), (u32, u32)>,
}

fn learn_path() -> PathBuf {
    home().join(".local/share/intent/learn.tsv")
}

impl Learn {
    pub fn load() -> Self {
        if std::env::var_os("INTENT_NO_LEARN").is_some() {
            return Learn::default();
        }
        let mut map = HashMap::new();
        if let Ok(s) = fs::read_to_string(learn_path()) {
            for line in s.lines() {
                let p: Vec<&str> = line.split('\t').collect();
                if p.len() == 4 {
                    if let (Ok(a), Ok(r)) = (p[2].parse::<u32>(), p[3].parse::<u32>()) {
                        map.insert((p[0].to_string(), p[1].to_string()), (a, r));
                    }
                }
            }
        }
        Learn { map }
    }

    /// The user has rejected this exact fix repeatedly: never make it again.
    pub fn blocked(&self, typed: &str, fixed: &str) -> bool {
        self.map
            .get(&(typed.to_string(), fixed.to_string()))
            .map(|&(a, r)| r >= 2 && r > a)
            .unwrap_or(false)
    }

    /// A fix the user has accepted often and never rejected.
    pub fn strong_fix(&self, typed: &str) -> Option<String> {
        self.map
            .iter()
            .filter(|((t, _), (a, r))| t == typed && *a >= 3 && *r == 0)
            .max_by_key(|(_, (a, _))| *a)
            .map(|((_, f), _)| f.clone())
    }
}

/// Record one accept/revert event (load-modify-save; the file is tiny).
pub fn learn_record(typed: &str, fixed: &str, accepted: bool) {
    if std::env::var_os("INTENT_NO_LEARN").is_some() {
        return;
    }
    let mut l = Learn::load();
    let e = l
        .map
        .entry((typed.to_string(), fixed.to_string()))
        .or_insert((0, 0));
    if accepted {
        e.0 += 1;
    } else {
        e.1 += 1;
    }
    let mut rows: Vec<((String, String), (u32, u32))> = l.map.into_iter().collect();
    if rows.len() > 500 {
        rows.sort_by_key(|(_, (a, r))| std::cmp::Reverse(a + r));
        rows.truncate(500);
    }
    let mut body = String::new();
    for ((t, f), (a, r)) in rows {
        body.push_str(&format!("{}\t{}\t{}\t{}\n", t, f, a, r));
    }
    if let Some(parent) = learn_path().parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(learn_path(), body);
}

fn run_with_timeout(argv: &[String], timeout_ms: u64) -> Vec<String> {
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return Vec::new();
                }
                let mut s = String::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = out.read_to_string(&mut s);
                }
                return s
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Vec::new();
                }
                std::thread::sleep(Duration::from_millis(8));
            }
            Err(_) => return Vec::new(),
        }
    }
}
