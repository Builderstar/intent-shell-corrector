//! Shell integration snippets printed by `intent init <shell>`.
//! They hook SPACE (fix the word just finished) and ENTER (fix the whole
//! line) into the native line editor of each shell.

pub const ZSH: &str = r##"# intent shell integration (zsh) -- eval "$(intent init zsh)"
(( ${+INTENT_BIN} )) || INTENT_BIN=intent

# SPACE: correct the word you just finished typing (only at end of line)
_intent-space() {
  if [[ -n $BUFFER && $CURSOR -eq ${#BUFFER} && ${BUFFER[-1]} != ' ' && ${INTENT_SPACE:-1} == 1 ]]; then
    local fixed
    fixed=$($INTENT_BIN fix --buffer "$BUFFER" 2>/dev/null)
    if [[ -n $fixed && $fixed != $BUFFER ]]; then
      BUFFER=$fixed
      CURSOR=${#BUFFER}
    fi
  fi
  LBUFFER+=' '
}
zle -N _intent-space
bindkey ' ' _intent-space
bindkey -M isearch ' ' self-insert

# ENTER: correct the whole line in context, show it, then execute
_intent-accept() {
  if [[ -n $BUFFER && ${INTENT_ENTER:-1} == 1 ]]; then
    local fixed
    fixed=$($INTENT_BIN correct --buffer "$BUFFER" 2>/dev/null)
    if [[ -n $fixed && $fixed != $BUFFER ]]; then
      BUFFER=$fixed
      CURSOR=${#BUFFER}
      zle -R
    fi
  fi
  zle .accept-line
}
zle -N accept-line _intent-accept

# CTRL-G: open the full intent editor on the current buffer
_intent-edit() {
  zle -I
  local out
  out=$($INTENT_BIN edit --buffer "$BUFFER")
  if [[ $? -eq 0 && -n $out ]]; then
    BUFFER=$out
    CURSOR=${#BUFFER}
  fi
  zle reset-prompt
}
zle -N _intent-edit
bindkey '^G' _intent-edit
"##;

pub const BASH: &str = r##"# intent shell integration (bash >= 4.3) -- eval "$(intent init bash)"
: "${INTENT_BIN:=intent}"

# SPACE: correct the word you just finished typing (only at end of line)
_intent_space() {
  if [[ -n $READLINE_LINE && $READLINE_POINT -eq ${#READLINE_LINE} && ${READLINE_LINE: -1} != ' ' && ${INTENT_SPACE:-1} == 1 ]]; then
    local fixed
    fixed=$("$INTENT_BIN" fix --buffer "$READLINE_LINE" 2>/dev/null)
    if [[ -n $fixed && $fixed != "$READLINE_LINE" ]]; then
      READLINE_LINE=$fixed
      READLINE_POINT=${#READLINE_LINE}
    fi
  fi
  READLINE_LINE="${READLINE_LINE:0:READLINE_POINT} ${READLINE_LINE:READLINE_POINT}"
  READLINE_POINT=$((READLINE_POINT + 1))
}
bind -x '" ": _intent_space'

# ENTER: correct the whole line, then accept (\C-x\C-a runs the fixer, \C-j accepts)
_intent_fix_line() {
  if [[ -n $READLINE_LINE && ${INTENT_ENTER:-1} == 1 ]]; then
    local fixed
    fixed=$("$INTENT_BIN" correct --buffer "$READLINE_LINE" 2>/dev/null)
    if [[ -n $fixed && $fixed != "$READLINE_LINE" ]]; then
      READLINE_LINE=$fixed
      READLINE_POINT=${#READLINE_LINE}
    fi
  fi
}
bind -x '"\C-x\C-a": _intent_fix_line'
bind '"\C-m": "\C-x\C-a\C-j"'

# CTRL-G: open the full intent editor on the current buffer
_intent_edit() {
  local out
  out=$("$INTENT_BIN" edit --buffer "$READLINE_LINE" </dev/tty)
  if [[ -n $out ]]; then
    READLINE_LINE=$out
    READLINE_POINT=${#READLINE_LINE}
  fi
}
bind -x '"\C-g": _intent_edit'
"##;

pub const FISH: &str = r##"# intent shell integration (fish) -- intent init fish | source
set -q INTENT_BIN; or set -g INTENT_BIN intent

function _intent_space
    set -l buf (commandline -b)
    set -l pos (commandline -C)
    if test -n "$buf"; and test $pos -eq (string length -- "$buf"); and test (string sub -s -1 -- "$buf") != ' '; and test "$INTENT_SPACE" != 0
        set -l fixed ($INTENT_BIN fix --buffer "$buf" 2>/dev/null | string collect)
        if test -n "$fixed"; and test "$fixed" != "$buf"
            commandline -r -- "$fixed"
        end
    end
    commandline -i ' '
end
bind ' ' _intent_space

function _intent_enter
    set -l buf (commandline -b)
    if test -n "$buf"; and test "$INTENT_ENTER" != 0
        set -l fixed ($INTENT_BIN correct --buffer "$buf" 2>/dev/null | string collect)
        if test -n "$fixed"; and test "$fixed" != "$buf"
            commandline -r -- "$fixed"
        end
    end
    commandline -f execute
end
bind \r _intent_enter

function _intent_edit
    set -l buf (commandline -b)
    set -l out ($INTENT_BIN edit --buffer "$buf")
    if test -n "$out"
        commandline -r -- "$out"
    end
    commandline -f repaint
end
bind \cg _intent_edit
"##;
