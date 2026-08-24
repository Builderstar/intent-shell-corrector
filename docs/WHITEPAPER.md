# intent: Recovering User Intent from Loosely Typed Shell Commands

**A context-based tokenizer and live correction engine for the command line**

v0.2.0 · July 2026

---

## Abstract

Command-line interfaces demand letter-perfect input: a single transposed
character turns an intention into an error, a retype, and a broken flow
state. We present *intent*, a small system that treats the command line as a
sequence of tokens drawn from *position-specific vocabularies* that the
machine already knows — installed executables, each command's subcommands and
flags, live system state (containers, branches, service units, ssh hosts),
and the filesystem itself. Against these vocabularies, a typing-aware edit
distance recovers the most probable intended token *while the user types*,
substituting it only under conservative confidence rules and learning
per-user from every rejected correction. The result transfers the tolerance
of natural-language interfaces ("not every word must be perfectly typed") to
the exact-execution world of the shell, without any external intelligence,
network dependency, or perceptible latency: the entire decision runs locally
in ~5 ms per keystroke event. intent is implemented as a single static Rust
binary that integrates with bash, zsh, and fish through their native line
editors, and ships a standalone editor for every other environment.

## 1. Problem

The dominant cost of expert command-line interaction is not thinking time but
*transcription accuracy*. Empirically, mistyped commands fall into a small
set of classes — omitted letters (`sud`), transpositions (`emaol`), adjacent
keys (`docler`), and abbreviations (`dkr`) — all of which preserve enough
signal to identify the intended token uniquely *given its context*. Yet the
shell discards that signal: `docker exce` is not "almost right", it is an
error, although `exce` is unambiguous among docker's ~35 subcommands.

The insight is that a command line is not free text. Almost every token
position ranges over a small, *enumerable, machine-knowable* vocabulary. A
corrector that knows those vocabularies can resolve typos that no
context-free spellchecker could touch — `emaol` is meaningless in general,
but among the container names actually running on this host it has exactly
one near neighbour.

## 2. Related work

Existing tooling covers adjacent problems but leaves this one open:

- **Post-hoc fixers** (thefuck; pay-respects, Rust) correct a command *after
  it failed* — a second round-trip, after the flow is already broken.
- **History suggesters** (fish autosuggestions, zsh-autosuggestions) surface
  previously typed lines but never repair typos and know nothing the history
  doesn't contain.
- **Completion frameworks** (zsh-autocomplete, inshellisense, carapace)
  require the typed prefix to be *correct*; `emaol` never prefix-matches
  `email`.
- **`zsh setopt correct`** corrects only the command word, only at execution
  time, and interactively interrupts.

intent occupies the missing quadrant: **correction (not just completion) ×
while typing (not post-hoc) × context-aware down to argument values**.

## 3. Design principles

1. **Validity always wins.** A token that is already a valid member of its
   vocabulary is never rewritten. The system can only move input *toward*
   validity.
2. **Refuse when unsure.** An ambiguous match (close runner-up) is left
   alone. A wrong correction costs more trust than ten missing ones.
3. **Explicit literals are sacred.** Quoting, escaping, `$vars`, globs, and
   free-text positions (`echo`, commit messages, regex patterns) are exempt
   by construction.
4. **Never block a keystroke.** All system probes are cached and
   timeout-killed; degradation is silent (fewer vocabularies, never latency).
5. **The user is the oracle.** Every reverted correction is remembered and
   vetoed after two rejections; every repeatedly accepted one is trusted
   beyond its score. Edge cases are not solved in advance — they are
   *converged upon* per user.
6. **Meet users where they are.** No replacement shell: hooks for the native
   line editors of bash/zsh/fish, one static binary, plus a built-in editor
   as the universal fallback.

## 4. Method

**Tokenize.** A quote/escape-aware scanner produces tokens with byte spans;
pipeline operators reset context so every segment of `a | b && c` gets its
own grammar.

**Classify.** Wrapper commands (`sudo`, `env`, …) are skipped to find the
effective command; a spec table (≈75 built-in commands, arbitrarily
extensible by user config) maps the position to a vocabulary: subcommands,
flags, or an argument *provider* — static lists, filesystem, or live probes
(`docker ps`, `git for-each-ref`, `systemctl list-unit-files`) with
per-provider TTL caches and hard kill deadlines.

**Score.** A weighted Damerau-Levenshtein distance encodes the empirical
typo distribution (omission 0.7, transposition 0.45, QWERTY-adjacent
substitution 0.4, other 1.0), extended with prefix-completion and
subsequence-abbreviation scoring and a log-scaled history-frequency prior.

**Decide.** A fix is emitted only within a length-scaled distance budget,
with context-dependent tightening (flags, final path segments, prose-adjacent
positions), and only when unambiguous — dead heats are refused unless
resolvable by principled tie-breaks (shortest prefix extension). Learned
vetoes override everything.

**Apply.** SPACE corrects the word just finished (one keystroke to revert);
ENTER corrects the whole line left-to-right, each fix feeding the context of
the next — which is what lets `sud doc exec -it emaol /bid/bas` cascade into
`sudo docker exec -it email /bin/bash`, the last hop resolved
segment-by-segment against the real filesystem.

## 5. Evaluation

On the development machine (Arch Linux, 2 613 PATH entries):

| Measure | Result |
|---|---|
| single-word fix (`intent fix`), warm | ~5 ms end-to-end process |
| full-line correction of the flagship example | ~12 ms |
| unit + integration tests | 35/35 passing |
| end-to-end pty test (editor) | `sud dokcer ecex` → `sudo docker exec` |
| in-situ bash session test | space-fix live; `echo` free text untouched |

Qualitatively, the confidence rules held in adversarial spot-checks: valid
lines pass through byte-identical; quoted typos survive; `git ch` (genuinely
ambiguous) is refused; `bas` resolves to `bash` (shortest prefix rule) while
`base32` remains reachable by completion.

## 6. Safety model

The highest-risk path is enter-time correction of a line that then executes.
Defenses are layered: exact-match immunity → ambiguity refusal → tight
budgets in dangerous positions (arguments that create paths are *never*
corrected) → learned veto → visible repaint before execution → global
opt-outs (`INTENT_ENTER=0`, `INTENT_SPACE=0`). The correction path never
executes any content from the typed line; dynamic probes are a fixed
allowlist plus explicitly user-authored provider commands.

## 7. Limitations and future work

Feedback learning currently captures accept/revert signals only in the
built-in editor, since shell keybindings cannot observe subsequent user
behavior. The adjacency model assumes QWERTY. Flag *values* are not modeled.

Planned directions: a PTY-proxy mode (tmux-style) reusing the engine
unchanged for shells we cannot hook; pluggable keyboard layouts; importing
completion-spec corpora (e.g. carapace) to grow command knowledge by an order
of magnitude; and richer feedback capture (e.g. detecting immediate manual
re-edits of corrected tokens as implicit reverts).

## 8. Conclusion

Exactness is the shell's contract with the machine — but it never needed to
be the user's contract with the shell. By grounding correction in what the
system verifiably knows about itself, intent removes the transcription tax on
command-line work while keeping every safeguard that exact execution demands.
The prototype demonstrates that this requires no AI service, no daemon, and
no new shell: only a careful grammar of the command line and a few
milliseconds of local computation per keystroke.

---

*Repository layout, algorithms, thresholds, and integration mechanics are
specified in `docs/TECHNICAL.md`.*
