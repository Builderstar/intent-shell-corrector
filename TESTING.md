# intent — Field Testing Checklist

Automated tests cover the engine; the items below are the things that only
real usage across real terminals can validate. Roughly ordered by value.

## Setup

```sh
intent doctor          # everything should look sane before you start
eval "$(intent init bash)"   # or zsh/fish variant, in the matching rc file
```

Keep `INTENT_ENTER=1` (default) during testing — you want to *notice*
corrections, and `^T`/backspace give you escape hatches.

## A. Daily-driver validation (the important one)

Just work normally for a few days with the integration enabled and note
every time intent does something you didn't want. Specifically watch for:

- [ ] A correction you had to revert twice — then verify it *stops happening*
      (that's the learning veto working; check `~/.local/share/intent/learn.tsv`).
- [ ] Any rewrite of free text you meant literally (unquoted commit message
      words, `echo` args, package names in `pacman -S`/`apt install`).
      These should essentially never happen — report any occurrence.
- [ ] Space press feeling laggy. It should be imperceptible; if not, run
      `time intent fix --buffer 'some line'` and check whether a cold dynamic
      provider is the cause (`INTENT_NO_DYNAMIC=1` to confirm).
- [ ] A destructive command corrected into a *different valid target*
      (`docker rm x` → other container). Thresholds should refuse near-ties,
      but this is the highest-value class of bug to catch.

## B. Terminal-environment matrix (tmux-likeness)

Same quick script in each: type `sud sl -la<space>`, `gti statsu<enter>`,
paste a multi-line snippet, run one TUI app (vim/htop), `^R` history search.

- [ ] bare TTY (ctrl-alt-F3)
- [ ] your terminal emulator(s)
- [ ] inside tmux
- [ ] over ssh (both directions: local hooks + remote hooks)
- [ ] zsh and fish if you use them (only bash was live-tested during dev)

Expected: pastes are never mangled (bracketed paste bypasses the space
hook); `^R` search still inserts plain spaces (zsh isearch is rebound;
verify bash/fish behavior); TUIs unaffected (hooks live in the line editor,
not the terminal).

## C. Edge inputs worth throwing at it

- [ ] filenames with spaces: `cat my\ fil<space>` and `cat "my fil<enter>`
- [ ] unicode args and paths: `touch übung.txt`, then `cat übng.txt<enter>`
- [ ] very long lines and multi-line pastes in the built-in editor — wrapped
      rows should redraw without duplicated prompts or blank lines
- [ ] mid-line editing: corrections must NOT fire when cursor isn't at EOL
- [ ] `sudo -u someuser cmd` shapes (wrapper flag-skipping is heuristic)
- [ ] flags with values: `git commit -m fixstuff` (unquoted) — should stay
- [ ] a slow/hung docker daemon (`systemctl stop docker` then type
      `docker exec …`) — worst case one 700 ms stall, then cached empty

## D. Learning behavior

- [ ] In `intent run`: make a fix happen, backspace-revert it, repeat once —
      confirm the pair never fires again.
- [ ] Delete `learn.tsv` and confirm behavior resets.
- [ ] `INTENT_NO_LEARN=1` disables both effects.

## E. User specs

Write a spec for one tool you actually use that intent doesn't know
(`~/.config/intent/specs.d/mytool.conf`), including one `static:` and one
`cmd:` provider, and confirm subcommand/arg correction + completion work.
The parser is silent about mistakes by design — `intent doctor` shows how
many user specs loaded.

## Reporting

For any misbehavior, capture:
```sh
intent tokens  --buffer '<the exact line>'
intent correct --buffer '<the exact line>'
intent doctor
```
Those three outputs pin down whether the bug is tokenization, vocabulary,
or scoring.
