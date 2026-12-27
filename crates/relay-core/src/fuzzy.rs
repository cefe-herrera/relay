//! Fuzzy matching for the command palette and quick open.

/// A match: higher scores are better; `positions` are the matched character
/// indices in the candidate, for highlighting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    pub positions: Vec<usize>,
}

/// Matches `query` as a subsequence of `candidate`, case-insensitively.
/// Consecutive characters, word starts and early matches score higher.
pub fn score(query: &str, candidate: &str) -> Option<Match> {
    let query: Vec<char> =
        query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return Some(Match { score: 0, positions: Vec::new() });
    }
    let chars: Vec<char> = candidate.chars().collect();
    let lower: Vec<char> = chars.iter().flat_map(|c| c.to_lowercase().next()).collect();
    if lower.len() != chars.len() || query.len() > chars.len() {
        return None;
    }

    // best[i][j]: best score matching query[..=i] with query[i] at candidate[j].
    const NONE: i32 = i32::MIN / 2;
    let mut best = vec![vec![NONE; chars.len()]; query.len()];
    let mut from = vec![vec![usize::MAX; chars.len()]; query.len()];
    let bonus = |j: usize| -> i32 {
        let boundary = j == 0
            || matches!(chars[j - 1], ' ' | '/' | '-' | '_' | '.' | ':' | '?' | '&' | '=')
            || (chars[j - 1].is_lowercase() && chars[j].is_uppercase());
        let start = if j == 0 { 6 } else { 0 };
        if boundary { 8 + start } else { 0 }
    };
    for i in 0..query.len() {
        let mut running = NONE;
        let mut running_from = usize::MAX;
        for j in 0..chars.len() {
            // `running` holds the best predecessor ending before j, with a gap.
            if i > 0 && j > 0 && best[i - 1][j - 1] > NONE {
                let gapped = best[i - 1][j - 1] - 1;
                if gapped > running {
                    running = gapped;
                    running_from = j - 1;
                }
            }
            if lower[j] != query[i] {
                if running > NONE {
                    running -= 1;
                }
                continue;
            }
            let base = 10 + bonus(j);
            if i == 0 {
                best[i][j] = base - (j as i32).min(10);
            } else {
                let adjacent = if j > 0 && best[i - 1][j - 1] > NONE {
                    best[i - 1][j - 1] + base + 12
                } else {
                    NONE
                };
                let gapped = if running > NONE { running + base } else { NONE };
                if adjacent >= gapped && adjacent > NONE {
                    best[i][j] = adjacent;
                    from[i][j] = j - 1;
                } else if gapped > NONE {
                    best[i][j] = gapped;
                    from[i][j] = running_from;
                }
            }
            if running > NONE {
                running -= 1;
            }
        }
    }

    let last = query.len() - 1;
    let (end, total) =
        best[last].iter().enumerate().max_by_key(|(_, s)| **s).map(|(j, s)| (j, *s))?;
    if total <= NONE {
        return None;
    }
    let mut positions = vec![0; query.len()];
    let mut j = end;
    for i in (0..query.len()).rev() {
        positions[i] = j;
        if i > 0 {
            j = from[i][j];
        }
    }
    Some(Match { score: total - (chars.len() as i32 / 8), positions })
}

/// Ranks `items` against `query`, best first. With an empty query every item
/// is kept in its original order.
pub fn rank<T>(
    query: &str,
    items: impl IntoIterator<Item = T>,
    text: impl Fn(&T) -> String,
) -> Vec<(T, Match)> {
    let mut ranked: Vec<(usize, T, Match)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(index, item)| score(query, &text(&item)).map(|m| (index, item, m)))
        .collect();
    ranked.sort_by(|a, b| b.2.score.cmp(&a.2.score).then(a.0.cmp(&b.0)));
    ranked.into_iter().map(|(_, item, m)| (item, m)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsequences_match_and_others_do_not() {
        assert!(score("sndrq", "Send Request").is_some());
        assert!(score("SR", "send request").is_some());
        assert!(score("xyz", "Send Request").is_none());
        assert!(score("requests", "request").is_none());
        assert_eq!(score("", "anything").map(|m| m.score), Some(0));
    }

    #[test]
    fn positions_point_at_the_matched_characters() {
        let m = score("sr", "Send Request").expect("matches");
        assert_eq!(m.positions, vec![0, 5]);
        let m = score("toggle", "Toggle Sidebar").expect("matches");
        assert_eq!(m.positions, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn better_matches_rank_first() {
        let items =
            vec!["Close Other Tabs", "Toggle Sidebar", "Send Request", "Settings", "Save Request"];
        let ranked: Vec<&str> =
            rank("se", items.clone(), |s| s.to_string()).into_iter().map(|(s, _)| s).collect();
        assert_eq!(&ranked[..2], &["Send Request", "Settings"]);
        let ranked: Vec<&str> =
            rank("sr", items.clone(), |s| s.to_string()).into_iter().map(|(s, _)| s).collect();
        assert!(matches!(ranked[0], "Send Request" | "Save Request"));
        let ranked: Vec<&str> =
            rank("tab", items.clone(), |s| s.to_string()).into_iter().map(|(s, _)| s).collect();
        assert_eq!(ranked[0], "Close Other Tabs");
        assert_eq!(rank("", items.clone(), |s| s.to_string()).len(), 5);
    }

    #[test]
    fn non_ascii_text_is_handled() {
        assert!(score("cafe", "Menú café").is_none());
        assert_eq!(score("café", "Menú café").expect("matches").positions, vec![5, 6, 7, 8]);
    }
}
