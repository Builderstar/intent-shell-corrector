# intent — Technical Documentation

Version 0.2.1 · single Rust binary · dependencies: `crossterm` (raw mode and
key/paste events) and `unicode-width` (terminal-cell measurement); rendering
is hand-written ANSI.

---

## 1. Problem model

A shell command line is treated as a sequence of **tokens in grammatical
positions**. Each position has a *vocabulary* — the finite set of strings that
are actually valid there on *this* machine at *this* moment:

| Position | Vocabulary source |
|---|---|
| first word of a pipeline segment | PATH executables + shell builtins + user-spec'd names |
| word after a known command | that command's subcommands |
| token starting with `-` | flags of the active (sub)command |
| argument of a known (sub)command | its provider: containers, branches, units, hosts, files… |
| token containing `/`, `~`, `.` | the filesystem, resolved segment-by-segment |
| argument of an unknown command | current directory entries (tight budget) |

Correction is then a constrained nearest-neighbour search: *given what the
user typed and where they typed it, which vocabulary member did they mean —
and are we sure enough to substitute it?*

## 2. Architecture and data flow

```
                 ┌──────────────────────────────────────────────────┐
 keystroke ──►   │ entry points                                     │
                 │  shell hook (space) ─► intent fix                │
                 │  shell hook (enter) ─► intent correct            │
                 │  built-in editor    ─► editor.rs (crossterm)     │
                 └───────────────┬──────────────────────────────────┘
                                 ▼
   tokenizer.rs ── quote/escape-aware scan, byte offsets preserved
                                 ▼
   engine.rs::analyze ── wrapper skipping, spec lookup, sub matching ──► Ctx
                                 ▼
   engine.rs::candidates_for ── vocabulary materialization
        │ static specs (spec.rs)      │ dynamic providers (corpus.rs)
        │ user specs (~/.config)      │ PATH scan, history, fs, ssh cfg
                                 ▼
   matcher.rs ── scoring (distance.rs + kbd.rs) + confidence rules
                                 ▼
   corpus.rs::Learn ── per-user veto/boost of specific (typed→fixed) pairs
                                 ▼
                     corrected token(s) / completion list
```

### Module inventory

| File | Responsibility | ~LOC |
|---|---|---|
| `tokenizer.rs` | tokens with byte spans, quote/escape state, operators | 170 |
| `kbd.rs` | QWERTY adjacency grid | 45 |
| `distance.rs` | weighted Damerau-Levenshtein (OSA) | 120 |
| `matcher.rs` | scoring, ranking, `confident_best` decision | 160 |
| `corpus.rs` | PATH/builtins/history/fs/ssh sources, cache, timeouts, learning store | 450 |
| `spec.rs` | static command grammar + user-spec model/parser/loader | 790 |
| `engine.rs` | context analysis, correction, completion | 600 |
| `editor.rs` | raw-mode interactive editor | 470 |
| `shell.rs` | bash/zsh/fish hook scripts | 130 |
| `main.rs` | CLI dispatch, REPL, doctor | 280 |

## 3. Tokenizer

`tokenize(line) -> Vec<Token>` where
`Token { text, raw, start, end, kind, quoted }`.

- **Byte spans** (`start..end`) let the engine replace a token surgically via
  `String::replace_range`, preserving all original whitespace and everything
  it chose not to touch.
- `text` is the *unquoted* content; `raw` is the original slice. A token is
  `quoted` if any part was inside `'…'`, `"…"`, or backslash-escaped —
  quoting is the user's explicit "this is literal" signal and exempts the
  token from correction.
- Operators (`&& || | ; & > >> < 2> 2>&1`, longest-first match) delimit
  pipeline segments. `segment_words` rebuilds the word context since the last
  operator, so `ls | grpe foo` treats `grpe` as a fresh command position.

## 4. Context analysis (`engine::analyze`)

Given the (already corrected) words preceding the target token:

1. **Wrapper stripping** — `sudo doas env nohup nice time command builtin
   exec watch xargs strace ltrace timeout` and `VAR=value` assignments are
   skipped, along with their immediate `-flags`, to find the *effective*
   command.
2. **Spec lookup** — effective command basename → `USpec` (user specs first,
   then built-ins; first name match wins).
3. **Subcommand resolution** — the first non-flag word after the command is
   the subcommand slot; if it matches a spec `Sub`, that sub's flags/provider
   become active.
4. Result: `Ctx::Command | Ctx::Known{spec, sub, expect_sub} | Ctx::Unknown`.

Because `correct_line` walks left-to-right and feeds *corrected* words back
into the context, a cascade like `sud doc exec -it emaol` resolves correctly:
fixing `sud`→`sudo` unlocks wrapper skipping, fixing `doc`→`docker` unlocks
the docker spec, which routes `emaol` to the live container names.

## 5. Scoring model

### 5.1 Edit distance (`distance.rs`)

Weighted optimal-string-alignment distance from *typed* to *candidate* with
costs modeling how humans actually mistype:

| Operation | Cost | Rationale |
|---|---|---|
| omitted letter (`sud`→`sudo`) | **0.7** | most common command typo |
| surplus letter | 1.0 | rarer |
| substitution, layout-adjacent (`docler`→`docker`, `dovker`→`docker`) | **0.4** | fat-finger |
| substitution, other | 1.0 | |
| transposition (`emaol`→`email`) | **0.45** | second most common typo |
| surplus letter doubling/neighbouring the previous key (`dockerr`, `dockker`, `dockert`) | **0.55** | trailing fat-finger |

Adjacency = Manhattan neighbourhood on a 4-row staggered key grid (`kbd.rs`).
The grid is selected once per process by `INTENT_LAYOUT`: `qwerty` (default),
`qwertz` (Hungarian/German: z/y swapped, so e.g. t/z are neighbours), or
`azerty` (French: a/q, z/w swapped, m on the home row). Case-insensitive.

### 5.2 Composite score (`matcher::score`)

Lower is better; 0 = exact.

```
score = raw − bonus,   floored at 0.01 for non-exact
raw   = 0                                if typed == cand (case-insensitive)
      = 0.15 + 0.01·(len(cand)−len(typed))   if cand startswith typed  (completion)
      = min(dist, 1.1 + 0.02·Δlen)           if typed ⊆ cand subsequence, len ≥ 3  ("dkr"→"docker")
      = dist                                 otherwise
bonus = history-frequency prior (command position), ≤ 0.45 (log-scaled)
```

### 5.3 The auto-correct decision (`matcher::confident_best`)

A fix is emitted only if **all** of:

1. the typed word is not itself in the vocabulary (validity always wins);
2. `best ≤ min(0.45 + 0.33·len(typed), 2.6, cap)` — the budget grows with
   word length; callers pass tighter `cap`s in risky contexts (flags 1.2,
   final path segment 1.8, prose-position file args 0.55);
3. ambiguity guards:
   - if `best > 0.35`, the runner-up must trail by ≥ 0.22;
   - if the runner-up ties within 0.05, the fix is allowed only when the best
     is a prefix of the runner-up (`sudo`/`sudoedit`) or both extend the
     typed prefix and the best is the shortest extension (`bas`→`bash`, not
     `basename`) — otherwise refuse (`git ch` stays `ch`).

### 5.4 Hard exemptions (`engine::correct_word_inner`)

Never corrected: quoted/escaped tokens, words < 2 chars, `$vars`, `#…`,
URLs, globs (`*?`), assignments (`=`), backticks, pure punctuation, pure
digits/punctuation, args of `NewPath` providers (`touch`, `mkdir`,
`cargo new`), free-text providers (`echo`, patterns of `grep/sed/awk/jq`),
and anything naming an existing path.

### 5.5 Path correction (`corpus::correct_path`)

Paths are corrected **segment-by-segment** against the real filesystem:
`/bid/bas` → resolve `/` → fuzzy-match `bid` among `/`'s subdirectories
(non-final segments must be directories) → descend into `/bin` → match `bas`
(cap 1.8 for final segments). `~` is expanded logically but preserved in the
output. On the first unresolvable segment the remainder is copied verbatim.

## 6. Corpus and dynamic providers

| Source | Refresh | Guard |
|---|---|---|
| PATH executables (regular files with `+x` only) | 120 s file cache, keyed by PATH hash | — |
| history frequency prior | read per invocation, last 256 KB per file (bash/zsh/fish/intent) | — |
| docker containers / images | 10 s / 30 s | 700 ms timeout, kill on expiry |
| git branches / remotes | 15 s / 60 s, **cache key includes cwd** | 400 ms |
| systemd units | 120 s | 900 ms |
| ssh hosts (`~/.ssh/config` + `known_hosts`) | 300 s | file parse only |
| Makefile targets | per invocation | file parse only |
| user `cmd:` providers | 30 s | 700 ms |

Provider processes run with stdin null / stderr null, are polled with
`try_wait`, and are killed at the deadline — a hung docker daemon can never
block a keystroke. Failures and non-zero exits yield an empty vocabulary,
which simply means "no correction in this position" (graceful degradation).
`INTENT_NO_DYNAMIC=1` disables all provider execution.

Cache files live in `$XDG_CACHE_HOME/intent/` with a first-line timestamp.

## 7. Learning layer (v0.2)

Store: `~/.local/share/intent/learn.tsv`, rows `typed⇥fixed⇥accepts⇥reverts`,
pruned to the 500 most-active pairs. Disabled by `INTENT_NO_LEARN=1`.

Semantics (deliberately asymmetric — negative feedback is stronger):

- **Veto**: a pair with `reverts ≥ 2 && reverts > accepts` is never applied
  again, regardless of score. This is the pressure valve for every edge case
  the thresholds get wrong for a particular user.
- **Rescue**: a pair with `accepts ≥ 3 && reverts == 0` is applied even when
  scoring alone is not confident — but only in *command position* and only if
  the target is a real command. (Command-word habits like `dkc`→`docker` are
  personal and highly repetitive; argument positions are too context-volatile
  to rescue safely.)

Feedback capture (built-in editor / `intent run`): a SPACE-fix immediately
followed by BACKSPACE records a revert; fixes still present when the line is
submitted record accepts. The one-shot `fix`/`correct` entry points *consult*
the store but cannot capture feedback (a shell keybinding cannot observe what
the user does next); this is an accepted limitation.

## 8. Command knowledge

### 8.1 Built-in specs

~75 commands. Static tables (`&'static` data, zero startup cost) covering
git, docker/podman, systemctl, journalctl, kubectl, helm, terraform/tofu, go,
cargo, npm/pnpm/yarn, pip, apt/dnf, pacman, brew, ssh/scp/rsync, tmux, ip,
nmcli, ufw, make, tar, ffmpeg, coreutils flag-sets (ls/rm/cp/mv/ln/cat/…) and
more. Each `Spec` = flags + subcommands + argument `Provider`; each `Sub` =
flags + provider.

### 8.2 User specs

`~/.config/intent/specs.conf` and `~/.config/intent/specs.d/*.conf` (sorted).
Parsed at engine start into the same owned model (`USpec`) that built-ins are
converted into; **user specs shadow built-ins by name** and their command
names are treated as valid commands even when absent from PATH (aliases,
functions, sandboxed tools).

```
# one block per command
command mycli
  flags --verbose -v          # top-level flags
  arg files                   # default argument provider
  sub deploy : flags --env ; arg static:staging,production
  sub logs : arg cmd:mycli list-services
  sub status
```

Provider grammar: `none | files | dirs | newpath | commands |
static:a,b,c | cmd:program args…` (`cmd:` output lines become the
vocabulary; cached 30 s, 700 ms timeout).

## 9. Shell integration mechanics

The same engine backs four entry points. In-shell hooks (`intent init`):

- **zsh** — a ZLE widget on `' '` calls `intent fix --buffer "$BUFFER"` and
  rewrites `BUFFER` (only when the cursor is at end-of-line); `accept-line`
  is wrapped to run `intent correct` and repaint before `.accept-line`;
  `^G` opens the full editor. Incremental search rebinds space to
  `self-insert`.
- **bash (≥ 4.3)** — `bind -x '" "'` for space; ENTER uses the two-step
  `"\C-m": "\C-x\C-a\C-j"` macro (fix, then accept-line) because `bind -x`
  handlers cannot invoke readline functions.
- **fish** — `bind ' '`/`bind \r` functions using `commandline -b/-C/-r`.

All hooks: correction applies only at end-of-line, `$(...)` capture means a
crash or garbage output degrades to "no change", `INTENT_SPACE=0` /
`INTENT_ENTER=0` gate each behavior, and bracketed paste (default in modern
shells) bypasses the space binding so pastes are never mangled.

The built-in editor (`edit`/`run`) reads keys via crossterm (which prefers
`/dev/tty`) and draws on **stderr**, so stdout stays a clean data channel for
`BUFFER=$(intent edit …)` composition. It enables terminal bracketed-paste
mode so a paste is inserted and redrawn as one event, and tracks wrapped rows
using terminal-cell widths so overlong and multi-line buffers redraw cleanly.

## 10. Performance

Every space press spawns a fresh `intent fix` process (stateless by design —
no daemon, no shell state desync):

| Stage | Cost |
|---|---|
| process spawn + engine init (warm caches) | ~2–3 ms |
| PATH scan (cold, 2.6 k entries) | ~10 ms, then cached 120 s |
| correction decision (3 k candidates) | < 1 ms (O(n·m) DP on ≤ ~15-char words) |
| dynamic provider (cold) | ≤ timeout (400–900 ms), then cached |
| **total, typical** | **~5 ms** (cold flagship line: ~12 ms) |

No allocations are amortized across calls on purpose; at these sizes the
simple implementation wins on robustness.

## 11. Security considerations

- Provider commands are a fixed allowlist (built-ins) or explicitly written
  by the user into their own config (`cmd:`). Nothing from the *typed line*
  is ever executed by the correction path.
- `intent run` executes lines via `$SHELL -c` — identical trust model to
  typing into the shell itself.
- Cache/learn files live under the user's own XDG dirs with default perms.
- The enter-hook rewrites a command *that then executes*. Mitigations:
  exact-vocabulary matches always win, ambiguity guards, tight caps in
  dangerous positions, learned vetoes, `INTENT_ENTER=0` opt-out, and the
  corrected line being repainted before execution.

## 12. Known limitations

- Learning feedback is only captured in the built-in editor (see §7).
- `analyze` skips *all* leading flags of wrappers, so `sudo -u alice cmd`
  misidentifies `alice` as the command in rare shapes.
- Flag-value pairs (`-m <msg>`) are not modeled; unquoted flag values in
  file-arg positions rely on the tight 0.55 cap instead.
- Keyboard adjacency supports qwerty/qwertz/azerty via `INTENT_LAYOUT`;
  other layouts (dvorak, colemak, bépo) fall back to qwerty pricing.
- Bash < 4.3 lacks `bind -x` on space; use `intent run` there.
