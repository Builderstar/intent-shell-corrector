mod corpus;
mod distance;
mod editor;
mod engine;
mod kbd;
mod matcher;
mod shell;
mod spec;
mod tokenizer;

use engine::Engine;

const HELP: &str = "\
intent - context-based tokenizer & live typo-corrector for the command line

USAGE:
  intent fix      --buffer <LINE>   correct the last word of a partial line
                                    (prints the fixed line, or nothing)
  intent correct  --buffer <LINE>   correct a whole line, token by token
  intent complete --buffer <LINE>   print context-aware completions
  intent tokens   --buffer <LINE>   debug: show the tokenization
  intent edit    [--buffer <LINE>]  interactive editor; result on stdout
  intent run                        interactive REPL (edit + execute loop)
  intent init <bash|zsh|fish>       print shell integration script
  intent doctor                     diagnose setup, providers, cache, learning

SHELL SETUP:
  bash:  eval \"$(intent init bash)\"     (in ~/.bashrc)
  zsh:   eval \"$(intent init zsh)\"      (in ~/.zshrc)
  fish:  intent init fish | source        (in config.fish)

USER SPECS:
  Teach intent new commands in ~/.config/intent/specs.conf or specs.d/*.conf:
    command mycli
      flags --verbose -v
      sub deploy : flags --env ; arg static:staging,production
      sub logs : arg cmd:mycli list-services
      arg files

ENVIRONMENT:
  INTENT_SPACE=0        disable space-key correction (shell integration)
  INTENT_ENTER=0        disable whole-line correction on enter
  INTENT_NO_DYNAMIC=1   never run provider commands (docker/git/systemctl)
  INTENT_NO_LEARN=1     disable the correction-feedback learning store
  INTENT_AUTOCORRECT=0  start the editor with autocorrect off
  INTENT_LAYOUT=...     keyboard adjacency model: qwerty (default),
                        qwertz (hu/de), azerty (fr)
  INTENT_PROMPT=...     'intent run' prompt template; tokens {user} {host}
                        {dir} {cwd}   e.g. '{user}@{host} {dir} > '
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "fix" => {
            let buf = get_buffer(&args);
            let eng = Engine::new();
            if let Some(f) = eng.fix_line_end(&buf) {
                if f != buf {
                    println!("{}", f);
                }
            }
        }
        "correct" => {
            let buf = get_buffer(&args);
            let eng = Engine::new();
            println!("{}", eng.correct_line(&buf));
        }
        "complete" => {
            let buf = get_buffer(&args);
            let eng = Engine::new();
            for c in eng.completions(&buf, 15) {
                println!("{}", c);
            }
        }
        "tokens" => {
            let buf = get_buffer(&args);
            for t in tokenizer::tokenize(&buf) {
                println!(
                    "{:?}\t{}..{}\ttext={:?}\tquoted={}",
                    t.kind, t.start, t.end, t.text, t.quoted
                );
            }
        }
        "edit" => cmd_edit(&args),
        "run" => cmd_run(),
        "doctor" => cmd_doctor(),
        "--version" | "-V" | "version" => println!("intent {}", env!("CARGO_PKG_VERSION")),
        "init" => match args.get(1).map(String::as_str) {
            Some("zsh") => print!("{}", shell::ZSH),
            Some("bash") => print!("{}", shell::BASH),
            Some("fish") => print!("{}", shell::FISH),
            _ => {
                eprintln!("usage: intent init <bash|zsh|fish>");
                std::process::exit(2);
            }
        },
        "help" | "--help" | "-h" => print!("{}", HELP),
        other => {
            eprintln!("intent: unknown command '{}'\n", other);
            eprint!("{}", HELP);
            std::process::exit(2);
        }
    }
}

/// `--buffer VALUE` wins; otherwise remaining args are joined as the line.
fn get_buffer(args: &[String]) -> String {
    let mut buf: Option<String> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--buffer" && i + 1 < args.len() {
            buf = Some(args[i + 1].clone());
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    buf.unwrap_or_else(|| rest.join(" "))
}

fn cmd_edit(args: &[String]) {
    let initial = get_buffer(args);
    let eng = Engine::new();
    let hist = corpus::history_lines(1000);
    let mut ed = editor::Editor::new(&eng, "\u{00bb} ", &initial, hist);
    match ed.run() {
        Ok(editor::Outcome::Line(l)) => println!("{}", l),
        Ok(_) => std::process::exit(130),
        Err(e) => {
            eprintln!("intent: {}", e);
            std::process::exit(1);
        }
    }
}

fn cmd_run() {
    let eng = Engine::new();
    let mut hist = corpus::history_lines(1000);
    let shell_bin = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let template = std::env::var("INTENT_PROMPT").unwrap_or_else(|_| "{dir} \u{00bb} ".to_string());
    loop {
        let prompt = format_prompt(&template);
        let mut ed = editor::Editor::new(&eng, &prompt, "", hist.clone());
        match ed.run() {
            Ok(editor::Outcome::Line(line)) => {
                let line = line.trim().to_string();
                if line.is_empty() {
                    continue;
                }
                if line == "exit" || line == "quit" {
                    break;
                }
                let toks = tokenizer::tokenize(&line);
                let all_words = toks.iter().all(|t| t.kind == tokenizer::TokKind::Word);
                let words: Vec<&str> = toks.iter().map(|t| t.text.as_str()).collect();
                if words.first() == Some(&"cd") && all_words && words.len() <= 2 {
                    let target = words
                        .get(1)
                        .map(|s| corpus::expand_tilde(s))
                        .unwrap_or_else(|| corpus::home().display().to_string());
                    if let Err(e) = std::env::set_current_dir(&target) {
                        eprintln!("cd: {}: {}", target, e);
                    }
                } else {
                    let _ = std::process::Command::new(&shell_bin)
                        .arg("-c")
                        .arg(&line)
                        .status();
                }
                hist.push(line.clone());
                append_history(&line);
            }
            Ok(editor::Outcome::Cancelled) => continue,
            Ok(editor::Outcome::Eof) => break,
            Err(e) => {
                eprintln!("intent: {}", e);
                break;
            }
        }
    }
}

fn cmd_doctor() {
    println!("intent {}", env!("CARGO_PKG_VERSION"));
    if let Ok(exe) = std::env::current_exe() {
        println!("binary        : {}", exe.display());
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "(unset)".into());
    println!("shell         : {}", shell);

    // integration presence in rc files
    let home = corpus::home();
    let rcs = [
        ("bash", home.join(".bashrc")),
        ("zsh", home.join(".zshrc")),
        ("fish", home.join(".config/fish/config.fish")),
    ];
    for (name, rc) in &rcs {
        match std::fs::read_to_string(rc) {
            Ok(s) if s.contains("intent init") => {
                println!("integration   : {} hooked ({})", name, rc.display())
            }
            Ok(_) => println!("integration   : {} rc found, intent NOT hooked", name),
            Err(_) => {}
        }
    }

    let start = std::time::Instant::now();
    let eng = Engine::new();
    println!("engine init   : {} ms", start.elapsed().as_millis());
    println!(
        "commands      : {} executables/builtins on PATH",
        eng.commands.len()
    );
    let user_specs = spec::load_user_specs();
    println!(
        "specs         : {} total ({} user-defined)",
        eng.specs.len(),
        user_specs.len()
    );
    println!("history prior : {} distinct command words", eng.freq.len());
    println!(
        "learning      : {} correction pairs recorded{}",
        eng.learn.map.len(),
        if std::env::var_os("INTENT_NO_LEARN").is_some() {
            " (DISABLED)"
        } else {
            ""
        }
    );

    // provider availability (existence only; no commands are run)
    println!(
        "dynamic       : {}",
        if std::env::var_os("INTENT_NO_DYNAMIC").is_some() {
            "DISABLED"
        } else {
            "enabled"
        }
    );
    for p in ["git", "docker", "systemctl", "kubectl", "helm", "terraform"] {
        if eng.commands.iter().any(|c| c == p) {
            println!("provider      : {} available", p);
        }
    }

    // cache state
    let cache = std::env::var("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| home.join(".cache"))
        .join("intent");
    match std::fs::read_dir(&cache) {
        Ok(rd) => {
            let n = rd.count();
            println!("cache         : {} entries in {}", n, cache.display());
        }
        Err(_) => println!("cache         : empty ({})", cache.display()),
    }

    // sanity round-trip
    let demo = eng.correct_line("sud sl -la");
    println!("self-test     : 'sud sl -la' -> '{}'", demo);
}

/// Expand {user}, {host}, {dir} (basename) and {cwd} (full, ~-abbreviated)
/// in an INTENT_PROMPT template.
fn format_prompt(template: &str) -> String {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_default();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let cwd_path = std::env::current_dir().unwrap_or_default();
    let home = corpus::home();
    let cwd = match cwd_path.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => cwd_path.display().to_string(),
    };
    let dir = if cwd_path == home {
        "~".to_string()
    } else {
        cwd_path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| cwd_path.display().to_string())
    };
    template
        .replace("{user}", &user)
        .replace("{host}", &host)
        .replace("{cwd}", &cwd)
        .replace("{dir}", &dir)
}

fn append_history(line: &str) {
    use std::io::Write;
    let dir = corpus::home().join(".local/share/intent");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("history"))
    {
        let _ = writeln!(f, "{}", line);
    }
}
