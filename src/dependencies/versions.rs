use std::cmp::Ordering;

#[derive(Debug, PartialEq, Eq)]
enum Piece<'a> {
    Number(&'a str),
    Word(&'a str),
}

const LATER: [&str; 5] = ["post", "sp", "final", "ga", "release"];

pub fn compare(one: &str, other: &str) -> Ordering {
    let (one, other) = (pieces(one), pieces(other));
    for index in 0..one.len().max(other.len()) {
        let order = match (one.get(index), other.get(index)) {
            (Some(Piece::Number(one)), Some(Piece::Number(other))) => number(one, other),
            (Some(Piece::Word(one)), Some(Piece::Word(other))) => {
                is_later(one).cmp(&is_later(other)).then_with(|| one.cmp(other))
            }
            (Some(piece), other) => against(piece, other),
            (None, Some(piece)) => against(piece, None).reverse(),
            (None, None) => Ordering::Equal,
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    Ordering::Equal
}

fn against(piece: &Piece, other: Option<&Piece>) -> Ordering {
    match (piece, other) {
        (Piece::Word(word), None) if is_later(word) => Ordering::Greater,
        (Piece::Word(_), _) => Ordering::Less,
        (Piece::Number(digits), None) => number(digits, "0"),
        (Piece::Number(_), Some(_)) => Ordering::Greater,
    }
}

fn is_later(word: &str) -> bool {
    LATER.contains(&word)
}

fn number(one: &str, other: &str) -> Ordering {
    let (one, other) = (one.trim_start_matches('0'), other.trim_start_matches('0'));
    one.len().cmp(&other.len()).then_with(|| one.cmp(other))
}

fn pieces(version: &str) -> Vec<Piece<'_>> {
    let version = version.trim().trim_start_matches(['v', 'V', '=']);
    let version = version.split_once('+').map_or(version, |(version, _)| version);
    let mut pieces = Vec::new();
    let mut rest = version;
    while let Some(first) = rest.chars().next() {
        let same = |next: char| match first.is_ascii_digit() {
            true => next.is_ascii_digit(),
            false => next.is_alphabetic(),
        };
        if !first.is_ascii_digit() && !first.is_alphabetic() {
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let end = rest.find(|next| !same(next)).unwrap_or(rest.len());
        let (piece, left) = rest.split_at(end);
        pieces.push(if first.is_ascii_digit() { Piece::Number(piece) } else { Piece::Word(piece) });
        rest = left;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_in_order() {
        let sorted = [
            "0",
            "0.9",
            "1.0.0-alpha.1",
            "1.0.0-alpha.2",
            "1.0.0-beta",
            "1.0.0rc1",
            "1.0.0",
            "1.0.0.post1",
            "1.0.1",
            "1.2",
            "1.10",
            "v2.0.0",
            "2.0.0.1",
            "10.0",
        ];
        for (at, one) in sorted.iter().enumerate() {
            for (other_at, other) in sorted.iter().enumerate() {
                assert_eq!(compare(one, other), at.cmp(&other_at), "{one} {other}");
            }
        }
        for (one, other) in [("1.0", "1"), ("v1.2.0", "1.2"), ("1.0+build", "1.0"), ("01", "1")] {
            assert_eq!(compare(one, other), Ordering::Equal, "{one} {other}");
        }
    }
}
