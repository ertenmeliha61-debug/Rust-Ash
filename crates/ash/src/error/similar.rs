//! String similarity, for "did you mean" hints.

/// The Jaro distance (`String.jaro_distance/2`): 0 when the strings have nothing in common, 1 when they are equal.
pub(crate) fn jaro_distance(left: &str, right: &str) -> f64 {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    if left.is_empty() || right.is_empty() {
        return if left.len() == right.len() { 1.0 } else { 0.0 };
    }
    let window = (left.len().max(right.len()) / 2).saturating_sub(1);
    let mut taken = vec![false; right.len()];
    let mut left_matches = vec![];
    for (index, char) in left.iter().enumerate() {
        let start = index.saturating_sub(window);
        let end = (index + window + 1).min(right.len());
        if let Some(found) = (start..end).find(|i| !taken[*i] && right[*i] == *char) {
            taken[found] = true;
            left_matches.push(*char);
        }
    }
    if left_matches.is_empty() {
        return 0.0;
    }
    let right_matches = right.iter().zip(&taken).filter(|(_, taken)| **taken).map(|(c, _)| *c);
    let out_of_order = left_matches.iter().zip(right_matches).filter(|(a, b)| **a != *b).count();
    let matches = left_matches.len() as f64;
    let transpositions = (out_of_order / 2) as f64;
    (matches / left.len() as f64
        + matches / right.len() as f64
        + (matches - transpositions) / matches)
        / 3.0
}

#[cfg(test)]
mod tests {
    use super::jaro_distance;

    #[test]
    fn known_distances() {
        let close = |a: &str, b: &str, expected: f64| {
            let distance = jaro_distance(a, b);
            assert!((distance - expected).abs() < 1e-4, "{a}/{b}: {distance}");
        };
        close("same", "same", 1.0);
        close("any", "", 0.0);
        close("", "", 1.0);
        close("martha", "marhta", 0.9444);
        close("dwayne", "duane", 0.8222);
        close("dixon", "dicksonx", 0.7666);
        close("abc", "xyz", 0.0);
    }
}
