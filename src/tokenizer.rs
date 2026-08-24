//! Quote-aware shell-ish tokenizer that preserves byte offsets, so tokens
//! can be surgically replaced inside the original line.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokKind {
    Word,
    Operator,
}

#[derive(Debug, Clone)]
pub struct Token {
    /// Unquoted textual content (quotes/escapes removed) for Word tokens.
    pub text: String,
    /// Raw slice of the original line.
    pub raw: String,
    /// Byte offset of token start in the original line.
    pub start: usize,
    /// Byte offset one past the token end.
    pub end: usize,
    pub kind: TokKind,
    /// True if any part of the token was quoted or escaped.
    pub quoted: bool,
}

/// Longest-first so multi-char operators win.
const OPERATORS: &[&str] = &["2>&1", "&&", "||", ">>", "2>", ";", "|", "&", ">", "<"];

fn operator_at(line: &str, i: usize) -> Option<&'static str> {
    OPERATORS
        .iter()
        .find(|op| line[i..].starts_with(**op))
        .copied()
}

pub fn tokenize(line: &str) -> Vec<Token> {
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut toks = Vec::new();
    let mut i = 0usize;

    while i < n {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if let Some(op) = operator_at(line, i) {
            toks.push(Token {
                text: op.to_string(),
                raw: op.to_string(),
                start: i,
                end: i + op.len(),
                kind: TokKind::Operator,
                quoted: false,
            });
            i += op.len();
            continue;
        }

        // word token
        let start = i;
        let mut text = String::new();
        let mut quoted = false;
        while i < n {
            if bytes[i].is_ascii_whitespace() {
                break;
            }
            if operator_at(line, i).is_some() {
                break;
            }
            let c = line[i..].chars().next().unwrap();
            match c {
                '\'' => {
                    quoted = true;
                    i += 1;
                    while i < n && bytes[i] != b'\'' {
                        let ch = line[i..].chars().next().unwrap();
                        text.push(ch);
                        i += ch.len_utf8();
                    }
                    if i < n {
                        i += 1; // closing quote
                    }
                }
                '"' => {
                    quoted = true;
                    i += 1;
                    while i < n && bytes[i] != b'"' {
                        if bytes[i] == b'\\' && i + 1 < n {
                            i += 1;
                        }
                        let ch = line[i..].chars().next().unwrap();
                        text.push(ch);
                        i += ch.len_utf8();
                    }
                    if i < n {
                        i += 1;
                    }
                }
                '\\' => {
                    quoted = true;
                    i += 1;
                    if i < n {
                        let ch = line[i..].chars().next().unwrap();
                        text.push(ch);
                        i += ch.len_utf8();
                    }
                }
                _ => {
                    text.push(c);
                    i += c.len_utf8();
                }
            }
        }
        toks.push(Token {
            text,
            raw: line[start..i].to_string(),
            start,
            end: i,
            kind: TokKind::Word,
            quoted,
        });
    }
    toks
}

/// Word texts of the pipeline segment (since the last operator) that ends
/// just before token index `upto`.
pub fn segment_words(toks: &[Token], upto: usize) -> Vec<String> {
    let mut out = Vec::new();
    for t in &toks[..upto.min(toks.len())] {
        match t.kind {
            TokKind::Operator => out.clear(),
            TokKind::Word => out.push(t.text.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_words_and_operators() {
        let t = tokenize("ls -la | grep foo && echo done");
        let texts: Vec<&str> = t.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(
            texts,
            vec!["ls", "-la", "|", "grep", "foo", "&&", "echo", "done"]
        );
        assert_eq!(t[2].kind, TokKind::Operator);
        assert_eq!(t[5].kind, TokKind::Operator);
    }

    #[test]
    fn offsets_reconstruct() {
        let line = "docker  exec -it  box /bin/sh";
        for t in tokenize(line) {
            assert_eq!(&line[t.start..t.end], t.raw);
        }
    }

    #[test]
    fn quotes_are_flagged() {
        let t = tokenize("git commit -m 'fix the bug'");
        assert_eq!(t[3].text, "fix the bug");
        assert!(t[3].quoted);
        assert!(!t[0].quoted);
    }

    #[test]
    fn escapes_are_flagged() {
        let t = tokenize("cat my\\ file.txt");
        assert_eq!(t[1].text, "my file.txt");
        assert!(t[1].quoted);
    }

    #[test]
    fn segment_resets_on_operator() {
        let t = tokenize("ls | grep foo");
        assert_eq!(
            segment_words(&t, 4),
            vec!["grep".to_string(), "foo".to_string()]
        );
    }
}
