//! Scoring and confidence rules: when is a correction *safe enough* to make
//! without asking? The cardinal sin is rewriting something the user meant.

use crate::distance::{is_subsequence, typo_distance};

#[derive(Debug, Clone)]
pub struct Candidate {
    pub value: String,
    /// Score bonus subtracted from the distance (e.g. history frequency).
    pub bonus: f64,
}

impl Candidate {
    pub fn new(v: impl Into<String>) -> Self {
        Candidate {
            value: v.into(),
            bonus: 0.0,
        }
    }
    pub fn with_bonus(v: impl Into<String>, bonus: f64) -> Self {
        Candidate {
            value: v.into(),
            bonus,
        }
    }
}

/// Effective score: lower is better. 0 means exact.
pub fn score(typed: &str, cand: &Candidate) -> f64 {
    let t = typed.to_lowercase();
    let c = cand.value.to_lowercase();
    let raw = if t == c {
        0.0
    } else if !t.is_empty() && c.starts_with(&t) {
        // pure completion; slightly favour shorter expansions
        0.15 + 0.01 * c.chars().count().saturating_sub(t.chars().count()) as f64
    } else {
        let mut d = typo_distance(typed, &cand.value);
        if t.chars().count() >= 3 && is_subsequence(&t, &c) {
            // abbreviation like "dkr" -> "docker"
            d = d.min(1.1 + 0.02 * c.chars().count().saturating_sub(t.chars().count()) as f64);
        }
        d
    };
    let s = raw - cand.bonus;
    if t == c {
        s.max(0.0)
    } else {
        s.max(0.01)
    }
}

/// Rank candidates ascending by score, keeping at most `max`.
pub fn rank<'a>(typed: &str, cands: &'a [Candidate], max: usize) -> Vec<(&'a Candidate, f64)> {
    let mut v: Vec<(&Candidate, f64)> = cands.iter().map(|c| (c, score(typed, c))).collect();
    v.sort_by(|x, y| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal));
    v.truncate(max);
    v
}

/// The auto-correct decision. Returns Some(fix) only when:
///   - the typed word is NOT already a valid candidate,
///   - the best match is within a length-scaled distance budget (and `cap`),
///   - the best match is either very close or clearly beats the runner-up.
pub fn confident_best(typed: &str, cands: &[Candidate], cap: f64) -> Option<String> {
    if cands.is_empty() {
        return None;
    }
    if cands.iter().any(|c| c.value == typed) {
        return None; // already valid: hands off
    }
    let ranked = rank(typed, cands, 4);
    let best = ranked[0].0.value.clone();
    let s1 = ranked[0].1;
    let len = typed.chars().count() as f64;
    let threshold = (0.45 + 0.33 * len).min(2.6).min(cap);
    if s1 > threshold {
        return None;
    }
    // ambiguity guard: if it wasn't a near-certain match, demand a clear margin
    let mut i = 1;
    while i < ranked.len() && ranked[i].0.value == best {
        i += 1;
    }
    if i < ranked.len() {
        let runner = &ranked[i].0.value;
        let s2 = ranked[i].1;
        let margin = s2 - s1;
        if s1 > 0.35 && margin < 0.22 {
            return None;
        }
        // dead-heat between two different words: only safe if the best is a
        // prefix of the runner-up ("sudo" vs "sudoedit"), or both merely
        // extend the typed prefix and the best is the shortest extension
        // ("bas" -> "bash", not "base32")
        if margin < 0.05 && !runner.starts_with(&best) {
            let t = typed.to_lowercase();
            let both_prefix =
                best.to_lowercase().starts_with(&t) && runner.to_lowercase().starts_with(&t);
            let best_is_shortest = best.chars().count() < runner.chars().count();
            if !(both_prefix && best_is_shortest) {
                return None;
            }
        }
    }
    Some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(names: &[&str]) -> Vec<Candidate> {
        names.iter().map(|n| Candidate::new(*n)).collect()
    }

    #[test]
    fn exact_match_is_left_alone() {
        assert_eq!(
            confident_best("exec", &c(&["exec", "exact"]), f64::INFINITY),
            None
        );
    }

    #[test]
    fn clear_typo_is_fixed() {
        assert_eq!(
            confident_best(
                "chekout",
                &c(&["checkout", "cherry-pick", "clone"]),
                f64::INFINITY
            ),
            Some("checkout".into())
        );
    }

    #[test]
    fn ambiguous_is_left_alone() {
        // "ch" could be checkout or cherry-pick: don't guess
        assert_eq!(
            confident_best("ch", &c(&["cherry", "chores"]), f64::INFINITY),
            None
        );
    }

    #[test]
    fn garbage_is_left_alone() {
        assert_eq!(
            confident_best("xqzw", &c(&["checkout", "clone"]), f64::INFINITY),
            None
        );
    }
}
