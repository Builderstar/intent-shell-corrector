//! Physical-adjacency model: substituting a neighbouring key is a much more
//! likely typo than a random one, and is billed cheaper. The grid is
//! selectable via INTENT_LAYOUT (qwerty default, qwertz, azerty) so that
//! e.g. z/y confusion on Hungarian/German boards prices correctly.

use std::sync::OnceLock;

pub(crate) const QWERTY: &[&str] = &[
    "`1234567890-=",
    " qwertyuiop[]\\",
    " asdfghjkl;'",
    " zxcvbnm,./",
];

/// German/Hungarian-style layout: z and y swapped relative to QWERTY.
/// (Accented key caps differ per country but command text never uses them.)
pub(crate) const QWERTZ: &[&str] = &[
    "`1234567890-=",
    " qwertzuiop[]\\",
    " asdfghjkl;'",
    " yxcvbnm,./",
];

/// French layout: a/q, z/w swapped, m moved to the home row.
pub(crate) const AZERTY: &[&str] = &[
    "`1234567890-=",
    " azertyuiop[]\\",
    " qsdfghjklm'",
    " wxcvbn,;:/",
];

fn rows() -> &'static [&'static str] {
    static SEL: OnceLock<&'static [&'static str]> = OnceLock::new();
    SEL.get_or_init(|| {
        match std::env::var("INTENT_LAYOUT")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "qwertz" | "hu" | "de" => QWERTZ,
            "azerty" | "fr" => AZERTY,
            _ => QWERTY,
        }
    })
}

fn pos_in(layout: &[&str], c: char) -> Option<(i32, i32)> {
    for (r, row) in layout.iter().enumerate() {
        if let Some(col) = row.chars().position(|x| x == c) {
            return Some((r as i32, col as i32));
        }
    }
    None
}

pub(crate) fn adjacent_in(layout: &[&str], a: char, b: char) -> bool {
    let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
    if a == b {
        return true;
    }
    match (pos_in(layout, a), pos_in(layout, b)) {
        (Some((r1, c1)), Some((r2, c2))) => (r1 - r2).abs() <= 1 && (c1 - c2).abs() <= 1,
        _ => false,
    }
}

pub fn adjacent(a: char, b: char) -> bool {
    adjacent_in(rows(), a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_qwerty() {
        assert!(adjacent_in(QWERTY, 'a', 's'));
        assert!(adjacent_in(QWERTY, 'a', 'q'));
        assert!(adjacent_in(QWERTY, 'c', 'v')); // dovker -> docker
        assert!(adjacent_in(QWERTY, 'k', 'l'));
        assert!(!adjacent_in(QWERTY, 'a', 'p'));
        assert!(!adjacent_in(QWERTY, 'q', 'm'));
    }

    #[test]
    fn layouts_differ_where_they_should() {
        // t/z are neighbours on QWERTZ but not on QWERTY
        assert!(adjacent_in(QWERTZ, 't', 'z'));
        assert!(!adjacent_in(QWERTY, 't', 'z'));
        // c/v neighbours everywhere (the Hungarian example)
        assert!(adjacent_in(QWERTZ, 'c', 'v'));
        assert!(adjacent_in(AZERTY, 'c', 'v'));
        // a/z neighbours on AZERTY (a sits where q is on QWERTY)
        assert!(adjacent_in(AZERTY, 'a', 'z'));
    }
}
