//! The brain: classify each token's grammatical position within its pipeline
//! segment (command? subcommand? flag? typed argument? path?), gather the
//! matching vocabulary, and decide corrections/completions.

use std::collections::HashMap;

use crate::corpus::{self, Learn};
use crate::matcher::{self, Candidate};
use crate::spec::{self, ArgKind, Provider, UProvider, USpec, USub};
use crate::tokenizer::{self, TokKind};

pub struct Engine {
    pub commands: Vec<String>,
    pub freq: HashMap<String, f64>,
    /// User specs first, then built-ins (first match by name wins).
    pub specs: Vec<USpec>,
    pub learn: Learn,
    /// Test hook: intercept built-in dynamic providers.
    pub provider_override: Option<ProviderOverride>,
}

pub type ProviderOverride = Box<dyn Fn(Provider) -> Option<Vec<String>>>;

enum Ctx<'e> {
    /// First word of a segment: an executable / builtin.
    Command,
    /// A command we have a spec for.
    Known {
        spec: &'e USpec,
        sub: Option<&'e USub>,
        expect_sub: bool,
    },
    /// A command we know nothing about: fall back to filesystem args.
    Unknown,
}

/// A single applied fix, reported so callers can track accept/revert.
pub struct FixDetail {
    pub line: String,
    pub typed: String,
    pub fixed: String,
}

impl Engine {
    pub fn new() -> Self {
        let mut commands = corpus::commands();
        let specs = spec::load_all();
        // user-spec'd commands are valid even if not on PATH (aliases, etc.)
        for s in spec::load_user_specs() {
            if !commands.contains(&s.name) {
                commands.push(s.name);
            }
        }
        Engine {
            commands,
            freq: corpus::history_freq(),
            specs,
            learn: Learn::load(),
            provider_override: None,
        }
    }

    fn find_spec(&self, name: &str) -> Option<&USpec> {
        self.specs.iter().find(|s| s.name == name)
    }

    fn provider_values(&self, p: Provider) -> Vec<String> {
        if let Some(f) = &self.provider_override {
            if let Some(v) = f(p) {
                return v;
            }
        }
        spec::provider_values(p)
    }

    fn uvalues(&self, up: &UProvider) -> Vec<String> {
        match up {
            UProvider::P(p) => self.provider_values(*p),
            UProvider::Static(v) => v.clone(),
            UProvider::Cmd(argv) => {
                let key = format!("user_{:x}", corpus::hash_str(&argv.join(" ")));
                corpus::provider_cmd_owned(&key, argv, 30, 700)
            }
        }
    }

    /// Determine the grammatical context given the corrected words that
    /// precede the token of interest (within its pipeline segment).
    fn analyze(&self, prev: &[String]) -> Ctx<'_> {
        let mut rest: &[String] = prev;
        loop {
            match rest.first() {
                Some(w) if spec::WRAPPERS.contains(&w.as_str()) || w.contains('=') => {
                    rest = &rest[1..];
                    while rest.first().map(|f| f.starts_with('-')).unwrap_or(false) {
                        rest = &rest[1..];
                    }
                }
                _ => break,
            }
        }
        if rest.is_empty() {
            return Ctx::Command;
        }
        let cmd = base_name(&rest[0]);
        let Some(sp) = self.find_spec(&cmd) else {
            return Ctx::Unknown;
        };
        let mut sub: Option<&USub> = None;
        let mut saw_word = false;
        for w in &rest[1..] {
            if w.starts_with('-') {
                continue;
            }
            saw_word = true;
            sub = sp.subs.iter().find(|s| s.name == w.as_str());
            break;
        }
        Ctx::Known {
            spec: sp,
            sub,
            expect_sub: !sp.subs.is_empty() && !saw_word,
        }
    }

    /// Vocabulary for the token in this context, plus the file-ish behavior
    /// that applies if the vocabulary route yields nothing.
    fn candidates_for(&self, ctx: &Ctx, current: &str) -> (Vec<Candidate>, ArgKind) {
        match ctx {
            Ctx::Command => {
                let v = self
                    .commands
                    .iter()
                    .map(|c| {
                        Candidate::with_bonus(c.clone(), self.freq.get(c).copied().unwrap_or(0.0))
                    })
                    .collect();
                (v, ArgKind::Other)
            }
            Ctx::Unknown => (Vec::new(), ArgKind::Files),
            Ctx::Known {
                spec,
                sub,
                expect_sub,
            } => {
                if current.starts_with('-') {
                    let mut set: Vec<Candidate> = sub
                        .map(|s| &s.flags)
                        .unwrap_or(&spec.flags)
                        .iter()
                        .map(|f| Candidate::new(f.clone()))
                        .collect();
                    if sub.is_some() {
                        set.extend(spec.flags.iter().map(|f| Candidate::new(f.clone())));
                    }
                    (set, ArgKind::Other)
                } else if *expect_sub {
                    (
                        spec.subs
                            .iter()
                            .map(|s| Candidate::new(s.name.clone()))
                            .collect(),
                        ArgKind::Other,
                    )
                } else {
                    let up = sub.map(|s| &s.arg).unwrap_or(&spec.arg);
                    (
                        self.uvalues(up).into_iter().map(Candidate::new).collect(),
                        up.kind(),
                    )
                }
            }
        }
    }

    /// Try to correct a single word given the (already corrected) words that
    /// precede it in its pipeline segment. Returns None when unsure.
    /// Applies learned feedback on top of the base decision.
    pub fn correct_word(&self, prev: &[String], word: &str, quoted: bool) -> Option<String> {
        match self.correct_word_inner(prev, word, quoted) {
            Some(f) if self.learn.blocked(word, &f) => None,
            Some(f) => Some(f),
            None => {
                // learned rescue: a fix this user has accepted repeatedly and
                // never reverted, applied only in command position
                if quoted || !matches!(self.analyze(prev), Ctx::Command) {
                    return None;
                }
                let f = self.learn.strong_fix(word)?;
                if self.commands.contains(&f) {
                    Some(f)
                } else {
                    None
                }
            }
        }
    }

    fn correct_word_inner(&self, prev: &[String], word: &str, quoted: bool) -> Option<String> {
        if quoted || word.chars().count() < 2 {
            return None;
        }
        if word.starts_with('$')
            || word.starts_with('#')
            || word.contains("://")
            || word.contains('*')
            || word.contains('?')
            || word.contains('=')
            || word.contains('`')
        {
            return None;
        }
        if !word.chars().any(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        if word
            .chars()
            .all(|c| c.is_ascii_digit() || ".:,-_".contains(c))
        {
            return None;
        }

        let ctx = self.analyze(prev);
        let (cands, kind) = self.candidates_for(&ctx, word);
        if kind == ArgKind::NewPath {
            return None;
        }

        let pathish = word.contains('/') || word.starts_with('~') || word.starts_with('.');
        if pathish {
            if std::path::Path::new(&corpus::expand_tilde(word)).exists() {
                return None;
            }
            return corpus::correct_path(word, kind == ArgKind::Dirs);
        }

        if word.starts_with('-') {
            return matcher::confident_best(word, &cands, 1.2);
        }

        if !cands.is_empty() {
            if let Some(f) = matcher::confident_best(word, &cands, f64::INFINITY) {
                return Some(f);
            }
        }

        // filesystem fallback for plain words in file-arg positions
        if matches!(kind, ArgKind::Files | ArgKind::Dirs) {
            if std::path::Path::new(word).exists() {
                return None;
            }
            let cwd = std::env::current_dir().ok()?;
            let ecands: Vec<Candidate> = corpus::dir_entries(&cwd, kind == ArgKind::Dirs)
                .into_iter()
                .map(Candidate::new)
                .collect();
            // words without path-ish shape get a much tighter budget, so we
            // never rewrite prose (e.g. an unquoted commit message word)
            let cap = if word.contains('.') { 1.6 } else { 0.55 };
            return matcher::confident_best(word, &ecands, cap);
        }
        None
    }

    /// Correct the final word of a partial line (used when SPACE is pressed).
    pub fn fix_line_end(&self, line: &str) -> Option<String> {
        self.fix_line_end_detail(line).map(|d| d.line)
    }

    /// Like `fix_line_end` but reports the (typed, fixed) pair for learning.
    pub fn fix_line_end_detail(&self, line: &str) -> Option<FixDetail> {
        let toks = tokenizer::tokenize(line);
        let idx = toks.iter().rposition(|t| t.kind == TokKind::Word)?;
        let t = &toks[idx];
        if t.end != line.len() {
            return None; // the user is not at the end of this word
        }
        let prev = tokenizer::segment_words(&toks, idx);
        let fixed = self.correct_word(&prev, &t.text, t.quoted)?;
        if fixed == t.text {
            return None;
        }
        let mut out = line.to_string();
        out.replace_range(t.start..t.end, &shell_escape(&fixed));
        Some(FixDetail {
            line: out,
            typed: t.text.clone(),
            fixed,
        })
    }

    /// Correct every word of a full line, left to right, feeding each fix
    /// back into the context of the following words.
    pub fn correct_line(&self, line: &str) -> String {
        let toks = tokenizer::tokenize(line);
        let mut out = String::new();
        let mut prev_end = 0usize;
        let mut seg: Vec<String> = Vec::new();
        for t in &toks {
            out.push_str(&line[prev_end..t.start]);
            prev_end = t.end;
            match t.kind {
                TokKind::Operator => {
                    seg.clear();
                    out.push_str(&t.raw);
                }
                TokKind::Word => match self.correct_word(&seg, &t.text, t.quoted) {
                    Some(f) => {
                        seg.push(f.clone());
                        out.push_str(&shell_escape(&f));
                    }
                    None => {
                        seg.push(t.text.clone());
                        out.push_str(&t.raw);
                    }
                },
            }
        }
        out.push_str(&line[prev_end..]);
        out
    }

    /// Completion candidates for the last (possibly empty) token of `line`.
    /// Returned values replace that whole token.
    pub fn completions(&self, line: &str, max: usize) -> Vec<String> {
        let toks = tokenizer::tokenize(line);
        let ends_word = toks
            .last()
            .map(|t| t.kind == TokKind::Word && t.end == line.len())
            .unwrap_or(false);
        let (prev, cur) = if ends_word {
            let idx = toks.len() - 1;
            (tokenizer::segment_words(&toks, idx), toks[idx].text.clone())
        } else {
            (tokenizer::segment_words(&toks, toks.len()), String::new())
        };
        let ctx = self.analyze(&prev);
        let (mut cands, kind) = self.candidates_for(&ctx, &cur);
        let want_fs = matches!(kind, ArgKind::Files | ArgKind::Dirs | ArgKind::NewPath)
            || cur.contains('/')
            || cur.starts_with('.')
            || cur.starts_with('~')
            || (cands.is_empty() && !matches!(ctx, Ctx::Command));
        if want_fs {
            cands.extend(path_completions(&cur, kind == ArgKind::Dirs));
        }
        if cands.is_empty() {
            return Vec::new();
        }
        let mut scored: Vec<(String, f64)> = if cur.is_empty() {
            cands.into_iter().map(|c| (c.value, -c.bonus)).collect()
        } else {
            cands
                .iter()
                .map(|c| (c.value.clone(), matcher::score(&cur, c)))
                .filter(|(_, s)| *s < 2.2)
                .collect()
        };
        scored.sort_by(|a, b| {
            a.1.partial_cmp(&b.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        let mut out: Vec<String> = Vec::new();
        for (v, _) in scored {
            if !out.contains(&v) {
                out.push(v);
                if out.len() == max {
                    break;
                }
            }
        }
        out
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

/// Span (start byte, text) of a word token that ends exactly at end-of-line.
pub fn last_token_span(line: &str) -> Option<(usize, String)> {
    let toks = tokenizer::tokenize(line);
    let t = toks.last()?;
    if t.kind == TokKind::Word && t.end == line.len() {
        Some((t.start, t.text.clone()))
    } else {
        None
    }
}

pub fn shell_escape(s: &str) -> String {
    const SPECIAL: &str = " \t'\"\\$&|;<>(){}";
    if s.chars().any(|c| SPECIAL.contains(c)) {
        let mut out = String::with_capacity(s.len() + 4);
        for ch in s.chars() {
            if SPECIAL.contains(ch) {
                out.push('\\');
            }
            out.push(ch);
        }
        out
    } else {
        s.to_string()
    }
}

fn base_name(s: &str) -> String {
    s.rsplit('/').next().unwrap_or(s).to_string()
}

fn path_completions(cur: &str, dirs_only: bool) -> Vec<Candidate> {
    let (dir_part, file_part) = match cur.rfind('/') {
        Some(i) => (&cur[..=i], &cur[i + 1..]),
        None => ("", cur),
    };
    let dir_real = if dir_part.is_empty() {
        std::path::PathBuf::from(".")
    } else {
        std::path::PathBuf::from(corpus::expand_tilde(dir_part))
    };
    let show_hidden = file_part.starts_with('.');
    corpus::dir_entries(&dir_real, dirs_only)
        .into_iter()
        .filter(|n| show_hidden || !n.starts_with('.'))
        .map(|name| {
            let mut full = String::from(dir_part);
            full.push_str(&name);
            if dir_real.join(&name).is_dir() {
                full.push('/');
            }
            Candidate::new(full)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eng() -> Engine {
        Engine {
            commands: [
                "sudo",
                "docker",
                "git",
                "ls",
                "cargo",
                "make",
                "ssh",
                "cd",
                "echo",
                "grep",
                "systemctl",
                "go",
                "terraform",
                "mycli",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            freq: HashMap::new(),
            specs: spec::builtin_specs(),
            learn: Learn::default(),
            provider_override: Some(Box::new(|p| match p {
                Provider::DockerContainers => {
                    Some(vec!["email".into(), "webapp".into(), "db".into()])
                }
                Provider::GitBranches => Some(vec![
                    "main".into(),
                    "develop".into(),
                    "feature/login".into(),
                ]),
                Provider::GitRemotes => Some(vec!["origin".into(), "upstream".into()]),
                _ => None,
            })),
        }
    }

    #[test]
    fn flagship_example() {
        let e = eng();
        assert_eq!(
            e.correct_line("sud doc exec -it emaol /bin/bash"),
            "sudo docker exec -it email /bin/bash"
        );
    }

    #[test]
    fn flagship_example_with_path_typos() {
        if !std::path::Path::new("/bin/bash").exists() {
            return; // fs-dependent
        }
        let e = eng();
        assert_eq!(
            e.correct_line("sud doc exec -it emaol /bid/bas"),
            "sudo docker exec -it email /bin/bash"
        );
    }

    #[test]
    fn git_subcommand_and_branch() {
        let e = eng();
        assert_eq!(e.correct_line("git chekout mian"), "git checkout main");
        assert_eq!(e.correct_line("git swich develp"), "git switch develop");
    }

    #[test]
    fn valid_lines_untouched() {
        let e = eng();
        assert_eq!(e.correct_line("git checkout main"), "git checkout main");
        assert_eq!(
            e.correct_line("docker exec -it email /bin/bash"),
            "docker exec -it email /bin/bash"
        );
    }

    #[test]
    fn free_text_untouched() {
        let e = eng();
        assert_eq!(e.correct_line("echo hello wrld"), "echo hello wrld");
    }

    #[test]
    fn quoted_untouched() {
        let e = eng();
        assert_eq!(
            e.correct_line("git commit -m 'fxi the bug'"),
            "git commit -m 'fxi the bug'"
        );
    }

    #[test]
    fn pipeline_segments_reset_context() {
        let e = eng();
        assert_eq!(e.correct_line("ls | grpe foo"), "ls | grep foo");
    }

    #[test]
    fn flags_corrected_conservatively() {
        let e = eng();
        assert_eq!(
            e.correct_line("docker exec -ti email"),
            "docker exec -it email"
        );
        assert_eq!(
            e.correct_line("docker exec -it email"),
            "docker exec -it email"
        );
    }

    #[test]
    fn fix_line_end_only_touches_last_word() {
        let e = eng();
        assert_eq!(e.fix_line_end("sud"), Some("sudo".to_string()));
        assert_eq!(
            e.fix_line_end("sudo docker exec -it emaol"),
            Some("sudo docker exec -it email".to_string())
        );
        assert_eq!(e.fix_line_end("sudo docker exec -it email"), None);
        assert_eq!(e.fix_line_end("sudo "), None);
    }

    #[test]
    fn fix_detail_reports_pair() {
        let e = eng();
        let d = e.fix_line_end_detail("sudo dockr").unwrap();
        assert_eq!(d.typed, "dockr");
        assert_eq!(d.fixed, "docker");
        assert_eq!(d.line, "sudo docker");
    }

    #[test]
    fn completions_are_contextual() {
        let e = eng();
        let comps = e.completions("docker ex", 5);
        assert_eq!(comps.first().map(String::as_str), Some("exec"));
        let comps = e.completions("docker exec -it e", 5);
        assert_eq!(comps.first().map(String::as_str), Some("email"));
        let comps = e.completions("git checkout f", 5);
        assert_eq!(comps.first().map(String::as_str), Some("feature/login"));
    }

    #[test]
    fn wrappers_are_skipped() {
        let e = eng();
        assert_eq!(
            e.correct_line("sudo systemctl statsu"),
            "sudo systemctl status"
        );
    }

    #[test]
    fn learned_revert_blocks_fix() {
        let mut e = eng();
        assert_eq!(e.fix_line_end("sud"), Some("sudo".to_string()));
        e.learn.map.insert(("sud".into(), "sudo".into()), (0, 2));
        assert_eq!(e.fix_line_end("sud"), None);
    }

    #[test]
    fn learned_accept_rescues_fix() {
        let mut e = eng();
        // "gti" -> "git" is normally confident; use something that is not:
        // a pair below any threshold, learned through repetition
        e.learn.map.insert(("dkr".into(), "docker".into()), (5, 0));
        // dkr is a subsequence abbreviation, may already fix; the point is
        // that a strongly accepted pair applies in command position
        assert_eq!(e.fix_line_end("dkr"), Some("docker".to_string()));
        // ...but not in argument positions
        assert_eq!(e.fix_line_end("echo dkr"), None);
    }

    #[test]
    fn user_spec_overrides_and_works() {
        let mut e = eng();
        e.commands.push("mycli".into());
        let user = spec::parse_spec_text(
            "command mycli\n  sub deploy : arg static:staging,production\n  arg none\n",
        );
        let mut specs = user;
        specs.extend(spec::builtin_specs());
        e.specs = specs;
        assert_eq!(
            e.correct_line("mycli depoly stagng"),
            "mycli deploy staging"
        );
        assert_eq!(
            e.correct_line("mycli deploy production"),
            "mycli deploy production"
        );
    }

    #[test]
    fn new_specs_present() {
        let e = eng();
        // terraform subcommand correction via new built-in spec
        assert_eq!(e.correct_line("terraform aply"), "terraform apply");
        assert_eq!(e.correct_line("go mod tdy"), "go mod tidy");
    }
}
