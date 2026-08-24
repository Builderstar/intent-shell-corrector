//! Weighted Damerau-Levenshtein (optimal string alignment) tuned for the
//! way humans actually mistype commands:
//!   - omitting a letter is cheap  ("sud"   -> "sudo")
//!   - transposing two letters is cheap ("emaol" -> "email")
//!   - hitting a neighbouring key is cheap ("docler" -> "docker")
//!   - a random wrong letter or a surplus letter costs full price

use crate::kbd::adjacent;

/// Cost of a letter the user omitted (present in candidate, not in typed).
const MISSING: f64 = 0.7;
/// Cost of a surplus letter the user typed.
const EXTRA: f64 = 1.0;
/// Cost of a surplus letter that doubles/neighbours the key before it.
const FAT_FINGER: f64 = 0.55;
/// Cost of two swapped letters.
const TRANSPOSE: f64 = 0.45;

fn sub_cost(x: char, y: char) -> f64 {
    if x == y {
        0.0
    } else if adjacent(x, y) {
        0.4
    } else {
        1.0
    }
}

/// Distance from what the user `typed` to a dictionary `cand`idate.
pub fn typo_distance(typed: &str, cand: &str) -> f64 {
    let a: Vec<char> = typed.to_lowercase().chars().collect();
    let b: Vec<char> = cand.to_lowercase().chars().collect();
    let (n, m) = (a.len(), b.len());
    if n == 0 {
        return m as f64 * MISSING;
    }
    if m == 0 {
        return n as f64 * EXTRA;
    }

    // a surplus letter that doubles or neighbours the previous key is a
    // classic fat-finger ("dockerr", "dockker") and is billed cheaper
    let del_cost = |i: usize| -> f64 {
        if i >= 2 && (a[i - 1] == a[i - 2] || adjacent(a[i - 1], a[i - 2])) {
            FAT_FINGER
        } else {
            EXTRA
        }
    };

    let mut d = vec![vec![0f64; m + 1]; n + 1];
    for i in 1..=n {
        d[i][0] = d[i - 1][0] + del_cost(i);
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j as f64 * MISSING;
    }
    for i in 1..=n {
        for j in 1..=m {
            let mut best = d[i - 1][j - 1] + sub_cost(a[i - 1], b[j - 1]);
            best = best.min(d[i - 1][j] + del_cost(i));
            best = best.min(d[i][j - 1] + MISSING);
            if i > 1
                && j > 1
                && a[i - 1] == b[j - 2]
                && a[i - 2] == b[j - 1]
                && a[i - 1] != a[i - 2]
            {
                best = best.min(d[i - 2][j - 2] + TRANSPOSE);
            }
            d[i][j] = best;
        }
    }
    d[n][m]
}

/// True if `abbr` is an in-order subsequence of `word` ("dkr" in "docker").
pub fn is_subsequence(abbr: &str, word: &str) -> bool {
    let w: Vec<char> = word.to_lowercase().chars().collect();
    let mut wi = 0usize;
    for c in abbr.to_lowercase().chars() {
        loop {
            if wi >= w.len() {
                return false;
            }
            wi += 1;
            if w[wi - 1] == c {
                break;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transposition_is_cheap() {
        assert!(typo_distance("emaol", "email") <= 0.5);
    }

    #[test]
    fn omission_is_cheap() {
        assert!(typo_distance("sud", "sudo") <= 0.75);
        assert!(typo_distance("bas", "bash") <= 0.75);
    }

    #[test]
    fn adjacent_key_is_cheap() {
        assert!(typo_distance("docler", "docker") <= 0.5); // l is next to k
        assert!(typo_distance("dovker", "docker") <= 0.5); // v is next to c
    }

    #[test]
    fn fat_finger_surplus_is_cheap() {
        assert!(typo_distance("dockerr", "docker") <= 0.6); // doubled key
        assert!(typo_distance("dockker", "docker") <= 0.6);
        assert!(typo_distance("dockert", "docker") <= 0.6); // t neighbours r
                                                            // a surplus letter unrelated to its neighbourhood stays full price
        assert!(typo_distance("dockerx", "docker") >= 0.9);
    }

    #[test]
    fn unrelated_is_expensive() {
        assert!(typo_distance("cat", "grep") > 2.0);
    }

    #[test]
    fn subsequence() {
        assert!(is_subsequence("dkr", "docker"));
        assert!(!is_subsequence("dkx", "docker"));
    }
}
