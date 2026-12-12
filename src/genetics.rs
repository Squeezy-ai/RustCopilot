//! Hemp plant genetics calculator for the game Rust.
//!
//! Genes are 6-character strings over the alphabet `{Y, G, H, X, W}` where
//! `Y` = yield, `G` = growth speed, `H` = hardiness, `X` = empty and
//! `W` = water usage.

/// The gene alphabet in tie-break priority order (`G` beats `Y`, etc.).
const PRIORITY: [char; 5] = ['G', 'Y', 'H', 'X', 'W'];

/// Candidate order used by [`best_parent`] (Y first, so a fully tied search
/// deterministically returns `YYYYYY`).
const CANDIDATE_ORDER: [char; 5] = ['Y', 'G', 'H', 'X', 'W'];

/// Validates a gene string: exactly 6 chars, each in `{Y, G, H, X, W}`.
///
/// # Errors
/// Returns a descriptive message when the string length or a character is invalid.
pub fn validate(genes: &str) -> Result<(), String> {
    if genes.chars().count() != 6 {
        return Err(format!(
            "invalid gene string {:?}: expected exactly 6 characters, got {}",
            genes,
            genes.chars().count()
        ));
    }
    for c in genes.chars() {
        if !PRIORITY.contains(&c) {
            return Err(format!(
                "invalid gene character {:?} in {:?}: allowed characters are Y, G, H, X, W",
                c, genes
            ));
        }
    }
    Ok(())
}

/// Picks the winning gene for one slot given the votes of the plant itself and
/// its (up to 4) orthogonal neighbors.
///
/// The winner is the most frequent gene; ties are broken by the fixed priority
/// `G > Y > H > X > W`.
fn win_slot(votes: &[char]) -> char {
    debug_assert!(!votes.is_empty() && votes.len() <= 5);
    let mut best = votes[0];
    let mut best_count = 0usize;
    for &candidate in PRIORITY.iter() {
        let count = votes.iter().filter(|&&v| v == candidate).count();
        if count > best_count {
            best = candidate;
            best_count = count;
        }
    }
    best
}

/// Cross-breeds a plant with up to 4 orthogonal neighbor plants.
///
/// For each of the 6 gene slots the offspring gene is the majority among the
/// plant's own slot gene and the same slot of the 4 neighbors (5 votes total).
/// Ties are broken by priority `G > Y > H > X > W`.
///
/// # Errors
/// Returns an error if any input fails [`validate`].
pub fn cross(own: &str, neighbors: [&str; 4]) -> Result<String, String> {
    validate(own)?;
    for n in &neighbors {
        validate(n)?;
    }
    let own: Vec<char> = own.chars().collect();
    let neighbors: Vec<Vec<char>> = neighbors
        .iter()
        .map(|n| n.chars().collect())
        .collect();
    let mut result = String::with_capacity(6);
    for slot in 0..6 {
        let mut votes = Vec::with_capacity(5);
        votes.push(own[slot]);
        for n in &neighbors {
            votes.push(n[slot]);
        }
        result.push(win_slot(&votes));
    }
    Ok(result)
}

/// Brute-forces the best parent plant to place as `neighbors[0]`.
///
/// Searches all 5^6 = 15625 possible parent gene strings and returns the one
/// whose cross with `own` and the remaining neighbors maximizes the number of
/// `target` genes in the offspring. The first candidate found (in a fixed
/// Y-first enumeration order) wins ties.
///
/// Returns `None` when any input fails [`validate`].
pub fn best_parent(own: &str, neighbors: [&str; 4], target: char) -> Option<String> {
    validate(own).ok()?;
    for n in &neighbors {
        validate(n).ok()?;
    }
    if !CANDIDATE_ORDER.contains(&target) {
        return None;
    }
    // Odometer over the candidate alphabet, most significant digit first,
    // so the very first candidate is "YYYYYY".
    let mut indices = [0usize; 6];
    let mut best: Option<(usize, String)> = None;
    for _ in 0..15625 {
        let candidate: String = indices.iter().map(|&i| CANDIDATE_ORDER[i]).collect();
        let rest = [neighbors[1], neighbors[2], neighbors[3]];
        if let Ok(offspring) = cross(own, [candidate.as_str(), rest[0], rest[1], rest[2]]) {
            let score = offspring.chars().filter(|&c| c == target).count();
            if best.as_ref().map_or(true, |(b, _)| score > *b) {
                best = Some((score, candidate));
            }
        }
        // Advance the odometer.
        for slot in (0..6).rev() {
            indices[slot] += 1;
            if indices[slot] < CANDIDATE_ORDER.len() {
                break;
            }
            indices[slot] = 0;
        }
    }
    best.map(|(_, genes)| genes)
}

/// Human-readable summary of a gene string.
///
/// Pure strains get a friendly description (e.g. `YYYYYY` -> `Y×6 (макс. урожай)`),
/// mixed strains list per-gene counts (e.g. `Y×4, G×2`).
///
/// # Errors
/// Returns an error message when the input fails [`validate`].
pub fn gene_summary(genes: &str) -> String {
    if let Err(e) = validate(genes) {
        return e;
    }
    let counts: Vec<(char, usize)> = PRIORITY
        .iter()
        .map(|&g| (g, genes.chars().filter(|&c| c == g).count()))
        .filter(|(_, n)| *n > 0)
        .collect();

    if let [(gene, 6)] = counts[..] {
        return match gene {
            'Y' => "Y×6 (макс. урожай)".into(),
            'G' => "G×6 (быстрый рост)".into(),
            'H' => "H×6 (живучесть)".into(),
            'X' => "X×6 (пустые гены)".into(),
            'W' => "W×6 (само-полив)".into(),
            _ => unreachable!("gene is from PRIORITY"),
        };
    }
    // Mixed strain: list counts, most frequent gene first, ties by priority.
    let mut counts = counts;
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| priority_rank(a.0).cmp(&priority_rank(b.0))));
    counts
        .iter()
        .map(|(g, n)| format!("{g}×{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn priority_rank(g: char) -> usize {
    PRIORITY.iter().position(|&c| c == g).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_accepts_good_genes() {
        assert_eq!(validate("YYYYYY"), Ok(()));
        assert_eq!(validate("YGHXWY"), Ok(()));
        assert_eq!(validate("GGGGGG"), Ok(()));
    }

    #[test]
    fn validate_rejects_bad_input() {
        assert!(validate("YYYYY").is_err()); // too short
        assert!(validate("YYYYYYY").is_err()); // too long
        assert!(validate("YYYYYA").is_err()); // bad character
        assert!(validate("yyyyyy").is_err()); // lowercase not allowed
        assert!(validate("").is_err()); // empty
    }

    #[test]
    fn cross_majority_wins() {
        // 3 Y votes beat 2 G votes regardless of priority.
        let out = cross("YYYYYY", ["YYYYYY", "YYYYYY", "GGGGGG", "GGGGGG"]).unwrap();
        assert_eq!(out, "YYYYYY");
    }

    #[test]
    fn cross_tie_broken_by_priority() {
        // 2 G votes vs 2 Y votes vs 1 X -> G wins by priority (G > Y > H > X > W).
        let out = cross("YYYYYY", ["GGGGGG", "GGGGGG", "XXXXXX", "YYYYYY"]).unwrap();
        assert_eq!(out, "GGGGGG");
    }

    #[test]
    fn cross_rejects_invalid_input() {
        assert!(cross("YYYYY", ["XXXXXX", "XXXXXX", "XXXXXX", "XXXXXX"]).is_err());
        assert!(cross("YYYYYY", ["XXXXX", "XXXXXX", "XXXXXX", "XXXXXX"]).is_err());
    }

    #[test]
    fn best_parent_finds_yyyyyy_for_empty_neighbors() {
        // All-Y target with empty (X) neighbors: every parent yields the same
        // cross, so the first enumerated candidate YYYYYY is returned.
        let parent = best_parent("XXXXXX", ["XXXXXX", "XXXXXX", "XXXXXX", "XXXXXX"], 'Y');
        assert_eq!(parent.as_deref(), Some("YYYYYY"));
    }

    #[test]
    fn best_parent_maximizes_target() {
        // own=YYYYYY, one G neighbor, rest empty: adding a Y parent gives
        // Y/Y/X tie broken towards Y in every slot -> 6/6 Y, the maximum.
        let parent = best_parent("YYYYYY", ["GGGGGG", "XXXXXX", "XXXXXX", "XXXXXX"], 'Y');
        assert_eq!(parent.as_deref(), Some("YYYYYY"));
    }

    #[test]
    fn best_parent_returns_none_for_invalid_input() {
        assert!(best_parent("YYYYY", ["XXXXXX", "XXXXXX", "XXXXXX", "XXXXXX"], 'Y').is_none());
        assert!(
            best_parent("YYYYYY", ["XXXXXX", "XXXXXX", "XXXXXX", "XXXXXX"], 'Z').is_none()
        );
    }

    #[test]
    fn gene_summary_pure_strains() {
        assert_eq!(gene_summary("YYYYYY"), "Y×6 (макс. урожай)");
        assert_eq!(gene_summary("GGGGGG"), "G×6 (быстрый рост)");
        assert_eq!(gene_summary("HHHHHH"), "H×6 (живучесть)");
        assert_eq!(gene_summary("WWWWWW"), "W×6 (само-полив)");
        assert_eq!(gene_summary("XXXXXX"), "X×6 (пустые гены)");
    }

    #[test]
    fn gene_summary_mixed_lists_counts() {
        assert_eq!(gene_summary("YYYYGG"), "Y×4, G×2");
        assert_eq!(gene_summary("GXHXYW"), "X×2, G×1, Y×1, H×1, W×1");
    }

    #[test]
    fn gene_summary_invalid_returns_error() {
        assert!(gene_summary("NOPE").starts_with("invalid"));
    }
}
