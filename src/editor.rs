//! Interactive line editor with live intent correction:
//!   SPACE     corrects the word you just finished (backspace reverts)
//!   TAB       completes / cycles context-aware candidates
//!   RIGHT/END accepts the ghost suggestion
//!   ENTER     fixes the final word and submits
//!   CTRL-T    toggles autocorrect

use std::io::{self, Stderr, Write};

use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers,
};
use crossterm::terminal;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::engine::{last_token_span, shell_escape, Engine};

pub enum Outcome {
    Line(String),
    Cancelled,
    Eof,
}

struct Comp {
    items: Vec<String>,
    idx: usize,
    start: usize,
}

struct Fix {
    old_buf: String,
    fixed_with_space: String,
    typed: String,
    fixed: String,
}

pub struct Editor<'a> {
    eng: &'a Engine,
    prompt: String,
    buf: String,
    cur: usize, // byte offset, always on a char boundary
    hist: Vec<String>,
    hist_idx: Option<usize>,
    hist_stash: String,
    comp: Option<Comp>,
    last_fix: Option<Fix>,
    /// Space-fixes applied this session and not reverted; recorded as
    /// accepted when the line is submitted.
    session_fixes: Vec<(String, String)>,
    autocorrect: bool,
    msg: Option<String>,
    out: Stderr,
    rendered: bool,
    render_cursor_row: usize,
    render_cursor_line: usize,
    render_cursor_col: usize,
    rendered_rows: usize,
    rendered_line_widths: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ScreenPos {
    row: usize,
    col: usize,
}

fn ctrl(k: &KeyEvent) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL)
}
fn alt(k: &KeyEvent) -> bool {
    k.modifiers.contains(KeyModifiers::ALT)
}

fn prev_boundary(s: &str, i: usize) -> usize {
    s[..i].char_indices().last().map(|(k, _)| k).unwrap_or(0)
}
fn next_boundary(s: &str, i: usize) -> usize {
    s[i..].chars().next().map(|c| i + c.len_utf8()).unwrap_or(i)
}

fn diff_snippet(old: &str, new: &str) -> String {
    let ot: Vec<&str> = old.split_whitespace().collect();
    let nt: Vec<&str> = new.split_whitespace().collect();
    for (a, b) in ot.iter().zip(nt.iter()) {
        if a != b {
            return format!("{} \u{2192} {}", a, b);
        }
    }
    "corrected".to_string()
}

fn comp_preview(items: &[String], idx: usize) -> String {
    let lo = idx.saturating_sub(2);
    let mut parts = Vec::new();
    for (i, it) in items.iter().enumerate().skip(lo).take(6) {
        if i == idx {
            parts.push(format!("[{}]", it));
        } else {
            parts.push(it.clone());
        }
    }
    format!("tab \u{21c6} {}", parts.join("  "))
}

fn cursor_pos(pos: ScreenPos, cols: usize) -> ScreenPos {
    if pos.col == cols {
        ScreenPos {
            row: pos.row + 1,
            col: 0,
        }
    } else {
        pos
    }
}

fn push_printable(out: &mut String, pos: &mut ScreenPos, ch: char, cols: usize) {
    let mut width = UnicodeWidthChar::width(ch).unwrap_or(0);
    let ch = if width > cols {
        width = 1;
        '?'
    } else {
        ch
    };
    if width > 0 && pos.col + width > cols {
        out.push_str("\r\n");
        pos.row += 1;
        pos.col = 0;
    }
    out.push(ch);
    pos.col += width;
}

fn push_display_text(out: &mut String, pos: &mut ScreenPos, text: &str, cols: usize) {
    for ch in text.chars() {
        match ch {
            '\n' => {
                out.push_str("\r\n");
                pos.row += 1;
                pos.col = 0;
            }
            '\t' => {
                let col = if pos.col == cols { 0 } else { pos.col };
                let spaces = 8 - col % 8;
                for _ in 0..spaces {
                    push_printable(out, pos, ' ', cols);
                }
            }
            '\u{7f}' => {
                push_printable(out, pos, '^', cols);
                push_printable(out, pos, '?', cols);
            }
            c if c <= '\u{1f}' => {
                push_printable(out, pos, '^', cols);
                push_printable(out, pos, (b'@' + c as u8) as char, cols);
            }
            c if c.is_control() => {
                for visible in format!("\\u{{{:x}}}", c as u32).chars() {
                    push_printable(out, pos, visible, cols);
                }
            }
            c => push_printable(out, pos, c, cols),
        }
    }
}

fn truncate_display(text: &str, max_width: usize) -> String {
    let mut out = String::new();
    let mut width = 0;
    for ch in text.chars() {
        let ch_width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if width + ch_width > max_width {
            break;
        }
        if ch_width > 0 || !out.is_empty() {
            out.push(ch);
        }
        width += ch_width;
    }
    out
}

fn viewport_start(total_rows: usize, cursor_row: usize, capacity: usize) -> usize {
    if total_rows <= capacity {
        return 0;
    }
    let max_start = total_rows - capacity;
    let mut start = cursor_row.saturating_sub(capacity / 2).min(max_start);
    if cursor_row >= start + capacity {
        start = cursor_row + 1 - capacity;
    }
    start
}

fn active_style_at(lines: &[&str], row: usize) -> &'static str {
    let mut style = "\x1b[0m";
    for line in lines.iter().take(row) {
        for (idx, _) in line.match_indices('\x1b') {
            let rest = &line[idx..];
            if rest.starts_with("\x1b[36m") {
                style = "\x1b[36m";
            } else if rest.starts_with("\x1b[90m") {
                style = "\x1b[90m";
            } else if rest.starts_with("\x1b[0m") {
                style = "\x1b[0m";
            }
        }
    }
    style
}

fn ansi_display_width(text: &str) -> usize {
    let mut width = 0;
    let mut rest = text;
    while let Some(start) = rest.find('\x1b') {
        width += UnicodeWidthStr::width(&rest[..start]);
        let escape = &rest[start..];
        let Some(end) = escape.find('m') else {
            return width + UnicodeWidthStr::width(escape);
        };
        rest = &escape[end + 1..];
    }
    width + UnicodeWidthStr::width(rest)
}

fn physical_rows(width: usize, cols: usize) -> usize {
    width.saturating_sub(1) / cols + 1
}

fn normalize_paste(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\0' => {}
            _ => out.push(ch),
        }
    }
    out
}

impl<'a> Editor<'a> {
    pub fn new(eng: &'a Engine, prompt: &str, initial: &str, hist: Vec<String>) -> Self {
        Editor {
            eng,
            prompt: prompt.to_string(),
            buf: initial.to_string(),
            cur: initial.len(),
            hist,
            hist_idx: None,
            hist_stash: String::new(),
            comp: None,
            last_fix: None,
            session_fixes: Vec::new(),
            autocorrect: std::env::var("INTENT_AUTOCORRECT")
                .map(|v| v != "0")
                .unwrap_or(true),
            msg: None,
            out: io::stderr(),
            rendered: false,
            render_cursor_row: 0,
            render_cursor_line: 0,
            render_cursor_col: 0,
            rendered_rows: 0,
            rendered_line_widths: Vec::new(),
        }
    }

    pub fn run(&mut self) -> io::Result<Outcome> {
        terminal::enable_raw_mode()?;
        if let Err(e) = crossterm::execute!(self.out, EnableBracketedPaste) {
            let _ = terminal::disable_raw_mode();
            return Err(e);
        }
        let result = self.event_loop();
        let cleanup_result = self.cleanup();
        let paste_result = crossterm::execute!(self.out, DisableBracketedPaste);
        let raw_result = terminal::disable_raw_mode();
        let outcome = result?;
        cleanup_result?;
        paste_result?;
        raw_result?;
        Ok(outcome)
    }

    fn event_loop(&mut self) -> io::Result<Outcome> {
        loop {
            self.render()?;
            let ev = event::read()?;
            let k = match ev {
                Event::Paste(text) => {
                    self.paste(&text);
                    continue;
                }
                Event::Resize(cols, _) => {
                    self.reflow_rendered(usize::from(cols).max(1));
                    continue;
                }
                Event::Key(k) => k,
                _ => continue,
            };
            if k.kind == KeyEventKind::Release {
                continue;
            }
            match k.code {
                KeyCode::Char('c') if ctrl(&k) => return Ok(Outcome::Cancelled),
                KeyCode::Char('d') if ctrl(&k) => {
                    if self.buf.is_empty() {
                        return Ok(Outcome::Eof);
                    }
                }
                KeyCode::Enter => {
                    self.comp = None;
                    if self.autocorrect && !alt(&k) {
                        if let Some(f) = self.eng.fix_line_end(&self.buf) {
                            self.buf = f;
                            self.cur = self.buf.len();
                        }
                    }
                    self.msg = None;
                    self.render()?;
                    for (t, f) in self.session_fixes.drain(..) {
                        crate::corpus::learn_record(&t, &f, true);
                    }
                    return Ok(Outcome::Line(self.buf.clone()));
                }
                KeyCode::Tab => self.tab(1),
                KeyCode::BackTab => self.tab(-1),
                KeyCode::Char(' ') if !ctrl(&k) && !alt(&k) => self.space(),
                KeyCode::Char('t') if ctrl(&k) => {
                    self.autocorrect = !self.autocorrect;
                    self.msg = Some(format!(
                        "autocorrect {}",
                        if self.autocorrect { "on" } else { "off" }
                    ));
                }
                KeyCode::Char('l') if ctrl(&k) => {
                    write!(self.out, "\x1b[2J\x1b[H")?;
                    self.rendered = false;
                    self.render_cursor_row = 0;
                    self.render_cursor_line = 0;
                    self.render_cursor_col = 0;
                    self.rendered_rows = 0;
                    self.rendered_line_widths.clear();
                }
                KeyCode::Char('u') if ctrl(&k) => {
                    self.buf.replace_range(..self.cur, "");
                    self.cur = 0;
                    self.reset_transients();
                }
                KeyCode::Char('k') if ctrl(&k) => {
                    self.buf.truncate(self.cur);
                    self.reset_transients();
                }
                KeyCode::Char('w') if ctrl(&k) => {
                    self.delete_word();
                    self.reset_transients();
                }
                KeyCode::Char('a') if ctrl(&k) => {
                    self.cur = 0;
                    self.reset_transients();
                }
                KeyCode::Home => {
                    self.cur = 0;
                    self.reset_transients();
                }
                KeyCode::Char('e') if ctrl(&k) => {
                    if self.cur == self.buf.len() {
                        self.accept_ghost();
                    }
                    self.cur = self.buf.len();
                }
                KeyCode::End => {
                    if self.cur == self.buf.len() {
                        self.accept_ghost();
                    }
                    self.cur = self.buf.len();
                }
                KeyCode::Right => {
                    if self.cur == self.buf.len() {
                        self.accept_ghost();
                    } else {
                        self.cur = next_boundary(&self.buf, self.cur);
                    }
                    self.comp = None;
                }
                KeyCode::Left => {
                    if self.cur > 0 {
                        self.cur = prev_boundary(&self.buf, self.cur);
                    }
                    self.comp = None;
                }
                KeyCode::Up => self.hist_prev(),
                KeyCode::Down => self.hist_next(),
                KeyCode::Backspace => self.backspace(),
                KeyCode::Delete => {
                    if self.cur < self.buf.len() {
                        let e = next_boundary(&self.buf, self.cur);
                        self.buf.replace_range(self.cur..e, "");
                    }
                    self.reset_transients();
                }
                KeyCode::Esc => self.reset_transients(),
                KeyCode::Char(ch) if !ctrl(&k) && !alt(&k) => {
                    self.reset_transients();
                    self.buf.insert(self.cur, ch);
                    self.cur += ch.len_utf8();
                }
                _ => {}
            }
        }
    }

    fn reset_transients(&mut self) {
        self.comp = None;
        self.msg = None;
        self.last_fix = None;
        self.hist_idx = None;
    }

    fn paste(&mut self, text: &str) {
        let text = normalize_paste(text);
        self.reset_transients();
        self.buf.insert_str(self.cur, &text);
        self.cur += text.len();
    }

    fn space(&mut self) {
        self.comp = None;
        self.msg = None;
        self.last_fix = None;
        if self.autocorrect && self.cur == self.buf.len() && !self.buf.ends_with(' ') {
            if let Some(d) = self.eng.fix_line_end_detail(&self.buf) {
                if d.line != self.buf {
                    self.msg = Some(format!(
                        "\u{2713} {}   (backspace reverts)",
                        diff_snippet(&self.buf, &d.line)
                    ));
                    let old = std::mem::replace(&mut self.buf, d.line);
                    self.cur = self.buf.len();
                    self.session_fixes.push((d.typed.clone(), d.fixed.clone()));
                    self.last_fix = Some(Fix {
                        old_buf: old,
                        fixed_with_space: format!("{} ", self.buf),
                        typed: d.typed,
                        fixed: d.fixed,
                    });
                }
            }
        }
        self.buf.insert(self.cur, ' ');
        self.cur += 1;
    }

    fn backspace(&mut self) {
        if let Some(f) = self.last_fix.take() {
            if self.cur == self.buf.len() && self.buf == f.fixed_with_space {
                self.buf = f.old_buf;
                self.cur = self.buf.len();
                self.msg = Some("reverted (won't repeat after 2 reverts)".into());
                self.comp = None;
                // learn from the rejection; drop from session accepts
                crate::corpus::learn_record(&f.typed, &f.fixed, false);
                if let Some(pos) = self
                    .session_fixes
                    .iter()
                    .rposition(|(t, x)| *t == f.typed && *x == f.fixed)
                {
                    self.session_fixes.remove(pos);
                }
                return;
            }
        }
        self.comp = None;
        self.msg = None;
        if self.cur > 0 {
            let p = prev_boundary(&self.buf, self.cur);
            self.buf.replace_range(p..self.cur, "");
            self.cur = p;
        }
    }

    fn tab(&mut self, dir: i32) {
        self.last_fix = None;
        if self.cur != self.buf.len() {
            return;
        }
        if self.comp.is_none() {
            let (start, _) = last_token_span(&self.buf).unwrap_or((self.buf.len(), String::new()));
            let items = self.eng.completions(&self.buf, 30);
            if items.is_empty() {
                self.msg = Some("no completions".into());
                return;
            }
            self.comp = Some(Comp {
                items,
                idx: 0,
                start,
            });
        } else if let Some(c) = &mut self.comp {
            let n = c.items.len() as i32;
            c.idx = ((c.idx as i32 + dir).rem_euclid(n)) as usize;
        }
        self.apply_comp();
    }

    fn apply_comp(&mut self) {
        let (item, start, preview) = {
            let c = self.comp.as_ref().unwrap();
            (
                c.items[c.idx].clone(),
                c.start,
                comp_preview(&c.items, c.idx),
            )
        };
        self.buf.truncate(start);
        self.buf.push_str(&shell_escape(&item));
        self.cur = self.buf.len();
        self.msg = Some(preview);
    }

    fn accept_ghost(&mut self) {
        if let Some(g) = self.ghost() {
            self.buf.push_str(&g);
            self.cur = self.buf.len();
            self.comp = None;
        }
    }

    fn hist_prev(&mut self) {
        if self.hist.is_empty() {
            return;
        }
        match self.hist_idx {
            None => {
                self.hist_stash = self.buf.clone();
                self.hist_idx = Some(self.hist.len() - 1);
            }
            Some(0) => {}
            Some(i) => self.hist_idx = Some(i - 1),
        }
        if let Some(i) = self.hist_idx {
            self.buf = self.hist[i].clone();
            self.cur = self.buf.len();
        }
        self.comp = None;
        self.msg = None;
        self.last_fix = None;
    }

    fn hist_next(&mut self) {
        match self.hist_idx {
            None => return,
            Some(i) if i + 1 < self.hist.len() => {
                self.hist_idx = Some(i + 1);
                self.buf = self.hist[i + 1].clone();
            }
            Some(_) => {
                self.hist_idx = None;
                self.buf = self.hist_stash.clone();
            }
        }
        self.cur = self.buf.len();
        self.comp = None;
        self.msg = None;
        self.last_fix = None;
    }

    fn delete_word(&mut self) {
        let mut p = self.cur;
        while p > 0 && self.buf[..p].ends_with(char::is_whitespace) {
            p = prev_boundary(&self.buf, p);
        }
        while p > 0 && !self.buf[..p].ends_with(char::is_whitespace) {
            p = prev_boundary(&self.buf, p);
        }
        self.buf.replace_range(p..self.cur, "");
        self.cur = p;
    }

    fn ghost(&self) -> Option<String> {
        if self.cur != self.buf.len() || self.buf.is_empty() || self.comp.is_some() {
            return None;
        }
        for h in self.hist.iter().rev() {
            if h.len() > self.buf.len() && h.starts_with(&self.buf) {
                return Some(h[self.buf.len()..].to_string());
            }
        }
        let (_, tok) = last_token_span(&self.buf)?;
        if tok.is_empty() {
            return None;
        }
        for it in self.eng.completions(&self.buf, 8) {
            if it.len() > tok.len() && it.starts_with(&tok) {
                return Some(it[tok.len()..].to_string());
            }
        }
        None
    }

    fn begin_redraw(&self, out: &mut String) {
        out.push('\r');
        if self.rendered && self.render_cursor_row > 0 {
            out.push_str(&format!("\x1b[{}A", self.render_cursor_row));
        }
        if !self.rendered {
            out.push_str("\x1b[2K");
            return;
        }
        for row in 0..self.rendered_rows {
            out.push_str("\x1b[2K");
            if row + 1 < self.rendered_rows {
                out.push_str("\x1b[1B\r");
            }
        }
        if self.rendered_rows > 1 {
            out.push_str(&format!("\x1b[{}A\r", self.rendered_rows - 1));
        }
    }

    fn reflow_rendered(&mut self, cols: usize) {
        if !self.rendered {
            return;
        }
        self.render_cursor_row = self
            .rendered_line_widths
            .iter()
            .take(self.render_cursor_line)
            .map(|width| physical_rows(*width, cols))
            .sum::<usize>()
            + self.render_cursor_col / cols;
        self.rendered_rows = self
            .rendered_line_widths
            .iter()
            .map(|width| physical_rows(*width, cols))
            .sum();
    }

    fn render(&mut self) -> io::Result<()> {
        let ghost = self.ghost().unwrap_or_default();
        let hint = self.msg.clone().unwrap_or_else(|| {
            if self.autocorrect {
                "space: autofix \u{00b7} tab: complete \u{00b7} \u{2192}: accept ghost \u{00b7} ^T: toggle".into()
            } else {
                "autocorrect OFF \u{00b7} ^T to re-enable".into()
            }
        });
        let (cols, rows) = terminal::size()
            .map(|(c, r)| (usize::from(c).max(1), usize::from(r).max(1)))
            .unwrap_or((80, 24));
        let hint_trunc = truncate_display(&hint, cols.saturating_sub(1));

        let mut input = String::new();
        input.push_str("\x1b[36m");
        let mut pos = ScreenPos::default();
        push_display_text(&mut input, &mut pos, &self.prompt, cols);
        input.push_str("\x1b[0m");
        push_display_text(&mut input, &mut pos, &self.buf[..self.cur], cols);
        let cursor = cursor_pos(pos, cols);
        push_display_text(&mut input, &mut pos, &self.buf[self.cur..], cols);
        if !ghost.is_empty() {
            input.push_str("\x1b[90m");
            push_display_text(&mut input, &mut pos, &ghost, cols);
            input.push_str("\x1b[0m");
        }
        let input_bottom = cursor_pos(pos, cols).row.max(cursor.row);
        for _ in pos.row..input_bottom {
            input.push_str("\r\n");
        }
        let lines: Vec<&str> = input.split("\r\n").collect();
        let show_hint = rows > 1;
        let capacity = if show_hint { rows - 1 } else { 1 };
        let start = viewport_start(lines.len(), cursor.row, capacity);
        let end = (start + capacity).min(lines.len());
        let cursor = ScreenPos {
            row: cursor.row - start,
            col: cursor.col,
        };

        let mut s = String::new();
        self.begin_redraw(&mut s);
        s.push_str(active_style_at(&lines, start));
        for (idx, line) in lines[start..end].iter().enumerate() {
            if idx > 0 {
                s.push_str("\r\n");
            }
            s.push_str(line);
        }
        s.push_str("\x1b[0m");
        let input_rows = end - start;
        let output_row = if show_hint {
            s.push_str("\r\n\x1b[90m");
            s.push_str(&hint_trunc);
            s.push_str("\x1b[0m");
            input_rows
        } else {
            input_rows - 1
        };
        s.push('\r');
        let rows_up = output_row - cursor.row;
        if rows_up > 0 {
            s.push_str(&format!("\x1b[{}A", rows_up));
        }
        if cursor.col > 0 {
            s.push_str(&format!("\x1b[{}C", cursor.col));
        }
        write!(self.out, "{}", s)?;
        self.out.flush()?;
        self.rendered = true;
        self.render_cursor_row = cursor.row;
        self.render_cursor_line = cursor.row;
        self.render_cursor_col = cursor.col;
        self.rendered_rows = input_rows + usize::from(show_hint);
        self.rendered_line_widths = lines[start..end]
            .iter()
            .map(|line| ansi_display_width(line))
            .collect();
        if show_hint {
            self.rendered_line_widths
                .push(UnicodeWidthStr::width(hint_trunc.as_str()));
        }
        Ok(())
    }

    fn cleanup(&mut self) -> io::Result<()> {
        let cols = terminal::size()
            .map(|(c, _)| usize::from(c).max(1))
            .unwrap_or(80);
        let mut s = String::new();
        self.begin_redraw(&mut s);
        s.push_str("\x1b[36m");
        let mut pos = ScreenPos::default();
        push_display_text(&mut s, &mut pos, &self.prompt, cols);
        s.push_str("\x1b[0m");
        push_display_text(&mut s, &mut pos, &self.buf, cols);
        s.push_str("\r\n");
        write!(self.out, "{}", s)?;
        self.out.flush()?;
        self.rendered = false;
        self.render_cursor_row = 0;
        self.render_cursor_line = 0;
        self.render_cursor_col = 0;
        self.rendered_rows = 0;
        self.rendered_line_widths.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_text_wraps_and_tracks_cursor_cells() {
        let mut out = String::new();
        let mut pos = ScreenPos::default();
        push_display_text(&mut out, &mut pos, ">> 1234567", 10);
        assert_eq!(out, ">> 1234567");
        assert_eq!(pos, ScreenPos { row: 0, col: 10 });
        assert_eq!(cursor_pos(pos, 10), ScreenPos { row: 1, col: 0 });

        push_display_text(&mut out, &mut pos, "x", 10);
        assert_eq!(out, ">> 1234567\r\nx");
        assert_eq!(pos, ScreenPos { row: 1, col: 1 });
    }

    #[test]
    fn display_text_handles_newlines_tabs_unicode_and_controls() {
        let mut out = String::new();
        let mut pos = ScreenPos::default();
        push_display_text(&mut out, &mut pos, "a\t界\n\x1bb", 12);
        assert_eq!(out, "a       界\r\n^[b");
        assert_eq!(pos, ScreenPos { row: 1, col: 3 });
    }

    #[test]
    fn pasted_newlines_are_normalized_without_losing_text() {
        assert_eq!(
            normalize_paste("one\r\ntwo\rthree\0four"),
            "one\ntwo\nthreefour"
        );
    }

    #[test]
    fn hint_truncation_uses_terminal_cell_width() {
        assert_eq!(truncate_display("ab界cd", 4), "ab界");
    }

    #[test]
    fn viewport_keeps_cursor_visible_without_exceeding_capacity() {
        assert_eq!(viewport_start(5, 4, 10), 0);
        assert_eq!(viewport_start(20, 19, 10), 10);
        assert_eq!(viewport_start(20, 10, 10), 5);
        assert_eq!(viewport_start(20, 0, 10), 0);
    }

    #[test]
    fn ansi_width_and_reflow_ignore_styles_and_track_wrapped_rows() {
        assert_eq!(ansi_display_width("\x1b[36mab界\x1b[0m"), 4);
        assert_eq!(physical_rows(0, 10), 1);
        assert_eq!(physical_rows(10, 10), 1);
        assert_eq!(physical_rows(11, 10), 2);
    }
}
