use std::borrow::Cow;
use std::sync::OnceLock;

use regex::Regex;

const TOKENS: &[u8] = include_bytes!("../../../data/tokens.bin");
const ENDINGS: [&[u8]; 7] = [b"'s", b"'t", b"'re", b"'ve", b"'m", b"'ll", b"'d"];

pub fn ratio(text: &[u8]) -> f64 {
    let short: Vec<u8>;
    let mut text = text;
    if text.len() < 20 && text.iter().any(|byte| matches!(byte, b'\n' | b'\r')) {
        short = text.iter().copied().filter(|byte| !matches!(byte, b'\n' | b'\r')).collect();
        text = &short;
    }
    let count: usize = pieces(&readable(text)).into_iter().map(|one| count(one.as_bytes())).sum();
    if count == 0 { 0.0 } else { text.len() as f64 / count as f64 }
}

fn readable(text: &[u8]) -> Cow<'_, str> {
    if let Ok(text) = str::from_utf8(text) {
        return Cow::Borrowed(text);
    }
    let mut whole = String::new();
    for chunk in text.utf8_chunks() {
        whole.push_str(chunk.valid());
        whole.extend(chunk.invalid().iter().map(|_| char::REPLACEMENT_CHARACTER));
    }
    Cow::Owned(whole)
}

fn is_letter(one: char) -> bool {
    static LETTER: OnceLock<Option<Regex>> = OnceLock::new();
    if one.is_ascii() {
        return one.is_ascii_alphabetic();
    }
    let letter = LETTER.get_or_init(|| Regex::new(r"\p{L}").ok()).as_ref();
    letter.is_some_and(|letter| letter.is_match(one.encode_utf8(&mut [0; 4])))
}

fn size(text: &str, is: impl Fn(char) -> bool) -> usize {
    text.find(|one| !is(one)).unwrap_or(text.len())
}

fn pieces(text: &str) -> Vec<&str> {
    let is_other = |one: char| !is_letter(one) && !one.is_numeric() && !one.is_whitespace();
    let is_end = |one: char| matches!(one, '\r' | '\n');
    let (mut pieces, mut rest) = (Vec::new(), text);
    while let Some(first) = rest.chars().next() {
        let next = rest[first.len_utf8()..].chars().next();
        let bytes = rest.as_bytes();
        let ending = ENDINGS.iter().find(|ending| {
            bytes.get(..ending.len()).is_some_and(|start| start.eq_ignore_ascii_case(ending))
        });
        let leads = !is_letter(first) && !first.is_numeric() && !is_end(first);
        let taken = if let Some(ending) = ending {
            ending.len()
        } else if is_letter(first) {
            size(rest, is_letter)
        } else if leads && next.is_some_and(is_letter) {
            first.len_utf8() + size(&rest[first.len_utf8()..], is_letter)
        } else if first.is_numeric() {
            rest.chars().take(3).take_while(|one| one.is_numeric()).map(char::len_utf8).sum()
        } else if is_other(first) || (first == ' ' && next.is_some_and(is_other)) {
            let taken = first.len_utf8() + size(&rest[first.len_utf8()..], is_other);
            taken + size(&rest[taken..], is_end)
        } else {
            let blank = &rest[..size(rest, char::is_whitespace)];
            let last = blank.chars().next_back().map_or(0, char::len_utf8);
            match blank.rfind(is_end) {
                Some(end) => end + 1,
                None if blank.len() > last && blank.len() < rest.len() => blank.len() - last,
                None => blank.len(),
            }
        };
        let (piece, after) = rest.split_at(taken);
        pieces.push(piece);
        rest = after;
    }
    pieces
}

fn number(at: usize) -> usize {
    let bytes = TOKENS[4 * at..4 * at + 4].try_into().unwrap_or_default();
    u32::from_le_bytes(bytes) as usize
}

fn rank(token: &[u8]) -> Option<usize> {
    let count = number(0);
    let text = 4 * (2 * count + 2);
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = usize::midpoint(low, high);
        let found = &TOKENS[text + number(1 + middle)..text + number(2 + middle)];
        match found.cmp(token) {
            std::cmp::Ordering::Equal => return Some(number(2 + count + middle)),
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
        }
    }
    None
}

fn count(piece: &[u8]) -> usize {
    if piece.len() < 2 || rank(piece).is_some() {
        return 1;
    }
    let mut edges: Vec<usize> = (0..=piece.len()).collect();
    let pair = |edges: &[usize], at: usize| {
        edges.get(at + 2).and_then(|end| rank(&piece[edges[at]..*end])).unwrap_or(usize::MAX)
    };
    let mut ranks: Vec<usize> = (0..piece.len()).map(|at| pair(&edges, at)).collect();
    while let Some((at, best)) = ranks.iter().enumerate().min_by_key(|(at, rank)| (**rank, *at)) {
        if *best == usize::MAX {
            break;
        }
        edges.remove(at + 1);
        ranks.remove(at + 1);
        ranks[at] = pair(&edges, at);
        if at > 0 {
            ranks[at - 1] = pair(&edges, at - 1);
        }
    }
    edges.len() - 1
}
