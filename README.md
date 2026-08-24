# intent

**Context-based tokenizer and live typo-corrector for the command line.**

`intent` transfers *user intent* into *literal commands*. Instead of requiring
every command to be typed letter-perfect, it corrects loosely typed input
while you type — the way a conversation with an AI tolerates typos — using
what the system actually knows: installed executables, each command's
subcommands and flags, live values (docker containers, git branches, systemd
units, ssh hosts), the filesystem, and your shell history.

```
you type:   sud doc exec -it emaol /bid/bas
you get:    sudo docker exec -it email /bin/bash
```

Every token is corrected **in context**: `sud` against executables, `doc`
against executables (sudo is recognized as a wrapper), `exec` against docker's
subcommands, `-it` against exec's flags, `emaol` against the *actual container
names on this machine*, and `/bid/bas` segment-by-segment against the real
filesystem.

A single Rust executable (~700 KB). Works in **bash, zsh,
and fish** via their native line editors — same portability philosophy as
tmux/fzf — plus a built-in standalone editor/REPL for everything else.

New in v0.2: a **learning layer** (corrections you revert twice are never
made again; command fixes you accept repeatedly are trusted), **user-defined
command specs** (teach intent any CLI in a 5-line config file), ~20 more
built-in specs (go, terraform, helm, nmcli, ufw, coreutils flag sets...),
and `intent doctor` for setup diagnosis.

## Interaction model

| Key | Effect |
|---|---|
| `SPACE` | corrects the word you just finished (in context). `BACKSPACE` immediately after reverts. |
| `ENTER` | corrects the whole line left-to-right (each fix feeds the context of the next), shows it, executes. |
| `TAB` | context-aware completion, repeated TAB cycles candidates *(built-in editor; in bash/zsh your normal completion stays)* |
| `→` / `END` | accept ghost suggestion from history/context *(built-in editor)* |
| `CTRL-G` | open the current line in the full intent editor (bash/zsh/fish) |
| `CTRL-T` | toggle autocorrect *(built-in editor)* |

## Install

```sh
cargo build --release
cp target/release/intent ~/.local/bin/
```

Shell integration (pick yours):

```sh
# ~/.bashrc          (bash >= 4.3)
eval "$(intent init bash)"

# ~/.zshrc
eval "$(intent init zsh)"

# ~/.config/fish/config.fish
intent init fish | source
```

Standalone (any shell/terminal, no integration needed):

```sh
intent run     # full REPL: live correction, ghost text, TAB cycling
intent edit    # edit one line, corrected result printed to stdout
```

The built-in editor handles bracketed pastes as one input event and soft-wraps
overlong or multi-line input using terminal-cell widths.

## How it decides (and when it refuses)

Corrections use a weighted Damerau-Levenshtein distance tuned for human
typing: omitted letters are cheap (`sud`→`sudo`), transpositions are cheap
(`emaol`→`email`), QWERTY-adjacent substitutions are cheap
(`docler`→`docker`), plus subsequence abbreviations (`dkr`→`docker`) and a
frequency prior from your shell history.

It deliberately **refuses** to correct when:

- the typed word is already a valid candidate (exact match wins, always)
- the match is ambiguous (a runner-up is too close and no tie-break applies)
- the token is quoted, escaped, a `$var`, a URL, a glob, an assignment, or a number
- the argument is free text (`echo`, `printf`, commit messages via quotes,
  `grep`/`sed`/`awk` patterns)
- the argument creates a new path (`touch`, `mkdir`, `cargo new`)
- an existing file/path is named exactly

## Command knowledge

Static specs (subcommands + flags + argument type) for: git, docker/podman,
systemctl, journalctl, kubectl, cargo, npm/pnpm/yarn, pip, apt/apt-get/dnf,
pacman, brew, ssh/scp/rsync, tmux, ip, make, tar, and more. Unknown commands
fall back to filesystem-argument behavior with a very tight correction budget.

Dynamic providers (cached, timeout-guarded, never block typing):

| Provider | Source |
|---|---|
| docker containers/images | `docker ps -a` / `docker images` |
| git branches/remotes | `git for-each-ref` / `git remote` (per-cwd cache) |
| systemd units | `systemctl list-unit-files` |
| ssh hosts | `~/.ssh/config` + `known_hosts` |
| make targets | `./Makefile` |
| executables | PATH scan (executable regular files only), cached |

## Teaching intent new commands (user specs)

Drop a file in `~/.config/intent/specs.d/` (or `~/.config/intent/specs.conf`):

```
command mycli
  flags --verbose -v
  arg files                                    # default argument provider
  sub deploy : flags --env ; arg static:staging,production
  sub logs : arg cmd:mycli list-services       # stdout lines become vocabulary
  sub status
```

Providers: `none | files | dirs | newpath | commands | static:a,b,c |
cmd:program args...`. User specs shadow built-ins by name, and their command
names count as valid commands even if they're aliases/functions not on PATH.

## Learning

intent remembers your verdicts in `~/.local/share/intent/learn.tsv`:

- revert the same fix twice (backspace right after it) and it is **never
  made again** — your personal edge cases fix themselves;
- accept the same command-word fix 3+ times with no reverts and it fires
  even when scoring alone would hesitate (`dkc` → `docker`).

Feedback is captured in the built-in editor / `intent run`. Disable with
`INTENT_NO_LEARN=1`.

## CLI

```
intent fix      --buffer <LINE>   fix last word of a partial line (space hook)
intent correct  --buffer <LINE>   fix a whole line token-by-token (enter hook)
intent complete --buffer <LINE>   context-aware completion candidates
intent tokens   --buffer <LINE>   debug tokenization
intent edit    [--buffer <LINE>]  interactive editor -> stdout
intent run                        interactive REPL
intent init <bash|zsh|fish>       print integration script
intent doctor                     diagnose setup, providers, cache, learning
```

## Configuration (environment)

| Var | Effect |
|---|---|
| `INTENT_SPACE=0` | disable space-press correction in shell integration |
| `INTENT_ENTER=0` | disable whole-line correction on enter |
| `INTENT_NO_DYNAMIC=1` | never run provider commands |
| `INTENT_NO_LEARN=1` | disable the feedback learning store |
| `INTENT_AUTOCORRECT=0` | start built-in editor with correction off |
| `INTENT_LAYOUT=qwertz` | keyboard adjacency model: `qwerty` (default), `qwertz` (hu/de), `azerty` (fr) |
| `INTENT_PROMPT='{user}@{host} {dir} » '` | `intent run` prompt template; tokens `{user}` `{host}` `{dir}` `{cwd}` |
| `INTENT_BIN=/path` | where the shell hooks find the binary |

## Documentation

- `docs/TECHNICAL.md` — full technical documentation (algorithms, thresholds,
  providers, integration mechanics, security model)
- `docs/WHITEPAPER.md` — concise white paper (problem, related work, method,
  evaluation, safety model)
- `TESTING.md` — field-testing checklist for real-world validation

## Local data and privacy

`intent` reads local shell history, executable names, filesystem entries, Git
branches, Docker resources, systemd units, and SSH host aliases to build its
correction vocabulary. It does not send that data to a network service. Cache,
history, and learning data are stored under `~/.cache/intent` and
`~/.local/share/intent`; remove those directories to reset local state.

## Honest caveats

- **Enter-correction executes what it corrected.** Thresholds are
  conservative and exact matches always win, but if you routinely run
  destructive commands on near-identical names (`docker rm prod` vs `prod2`),
  set `INTENT_ENTER=0` and rely on space-time corrections you can see.
- Correction only applies at the end of the line (where you're typing);
  mid-line edits are left alone by the shell hooks.
- Space-binding is bypassed during bracketed paste (modern bash/zsh/fish
  default), so pasted scripts are not mangled.

## Architecture

```
src/tokenizer.rs   quote/escape-aware tokenizer, byte-offset preserving
src/kbd.rs         QWERTY adjacency model
src/distance.rs    weighted Damerau-Levenshtein for human typos
src/matcher.rs     scoring + confidence rules (when is a fix safe?)
src/corpus.rs      PATH/builtins/history/fs/ssh sources, caching, timeouts
src/spec.rs        command grammar: subcommands, flags, argument providers
src/engine.rs      context analysis, correction, completion
src/editor.rs      raw-mode interactive editor (crossterm)
src/shell.rs       bash/zsh/fish integration snippets
```

## License

MIT. See [LICENSE](LICENSE).
