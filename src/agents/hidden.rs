use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use super::shown;
use crate::module::Severity;

const AROUND: usize = 24;
const FEW: usize = 4;
const RUN: usize = 4;
const TYPO: usize = 3;
const MANY: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Agent,
    Code,
    Recorder,
    Anyone,
}

#[derive(Debug)]
pub struct Hidden {
    pub moves_text: bool,
    pub severity: Severity,
    pub count: usize,
    pub sample: String,
    pub range: Range<usize>,
    pub seed: u64,
}

pub fn is_text(bytes: &[u8]) -> bool {
    let strange = bytes.utf8_chunks().map(|chunk| chunk.invalid().len()).sum::<usize>()
        + bytes.iter().filter(|byte| **byte == 0).count();
    !bytes.starts_with(b"\xff\xfe")
        && !bytes.starts_with(b"\xfe\xff")
        && (strange <= FEW || strange * 20 <= bytes.len())
}

pub fn scan(bytes: &[u8], reader: Reader, mut found: impl FnMut(Hidden)) {
    let mut rtl = None;
    let mut start = 0;
    let has_lines = bytes.contains(&b'\n');
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        let interesting = |byte: &u8| *byte >= 0x80 || matches!(byte, 0x08 | 0x1b | b'\r');
        let body = line.strip_suffix(b"\n").unwrap_or(line);
        let body = body.strip_suffix(b"\r").unwrap_or(body);
        if body.iter().any(interesting) {
            let rtl = *rtl.get_or_insert_with(|| {
                bytes.utf8_chunks().any(|chunk| chunk.valid().chars().any(is_right_to_left))
            });
            let context = Context { reader, rtl, first: start == 0, has_lines };
            read(body, start, &context, &mut found);
        }
        start += line.len();
    }
}

struct Context {
    reader: Reader,
    rtl: bool,
    first: bool,
    has_lines: bool,
}

#[derive(Default)]
struct Group {
    range: Option<Range<usize>>,
    count: usize,
    run: usize,
    longest: usize,
}

impl Group {
    fn add(&mut self, at: usize, length: usize) {
        let touching = self.range.as_ref().is_some_and(|range| range.end == at);
        self.run = if touching { self.run + 1 } else { 1 };
        self.longest = self.longest.max(self.run);
        let start = self.range.as_ref().map_or(at, |range| range.start);
        self.range = Some(start..at + length);
        self.count += 1;
    }
}

fn read(line: &[u8], start: usize, context: &Context, found: &mut impl FnMut(Hidden)) {
    let mut rest = characters(line).peekable();
    let (mut hidden, mut moving) = (Group::default(), Group::default());
    let (mut tagged, mut forced, mut unbalanced) = (false, false, false);
    let (mut speaks, mut orders) = (false, 0);
    let (mut spared, mut local) = (0, None);
    let mut open: Vec<char> = Vec::new();
    let mut flag: Option<Vec<usize>> = None;
    let (mut before, mut seen, mut gap) = (None, None, 0);
    while let Some((at, character)) = rest.next() {
        let next = rest.peek().map(|(_, next)| *next);
        let length = character.len_utf8();
        if let Some(tags) = &mut flag {
            let letter = ('\u{e0030}'..='\u{e0039}').contains(&character)
                || ('\u{e0061}'..='\u{e007a}').contains(&character);
            if letter && tags.len() < 6 {
                tags.push(at);
                before = Some(character);
                continue;
            }
            let whole = character == '\u{e007f}' && tags.len() >= 3;
            if !whole {
                tagged |= !tags.is_empty();
                tags.iter().for_each(|at| hidden.add(*at, 4));
            }
            flag = None;
            if whole {
                before = Some('\u{1f3f4}');
                continue;
            }
        }
        speaks |= is_right_to_left(character);
        match character {
            '\u{1f3f4}' => flag = Some(Vec::new()),
            '\u{202a}' | '\u{202b}' | '\u{2066}'..='\u{2068}' => {
                open.push(character);
                moving.add(at, length);
            }
            '\u{202d}' | '\u{202e}' => {
                forced = true;
                open.push(character);
                moving.add(at, length);
            }
            '\u{202c}' | '\u{2069}' => {
                let isolate = character == '\u{2069}';
                let pair = open.pop().map(|open| ('\u{2066}'..='\u{2068}').contains(&open));
                unbalanced |= pair != Some(isolate);
                moving.add(at, length);
            }
            '\u{8}' => hidden.add(at, length),
            '\u{1b}' if redraws(&line[at + 1..]) => {
                orders += usize::from(places_text(&line[at + 1..]));
                hidden.add(at, length);
            }
            '\r' if context.has_lines && next != Some('\r') && next.is_some() => {
                hidden.add(at, length);
            }
            '\u{feff}' if at == 0 && context.first => {}
            _ if is_invisible(character) => {
                let ahead = rest.clone().map(|(_, next)| next).take(TYPO + 1);
                let run = gap + 1 + ahead.clone().take_while(|next| is_invisible(*next)).count();
                let after = ahead.clone().find(|next| !is_invisible(*next));
                let near = [seen, after].into_iter().flatten().any(is_joined);
                let joined = near
                    || spared < TYPO
                        && *local
                            .get_or_insert_with(|| characters(line).any(|(_, c)| is_joined(c)));
                let loose = is_loose(character) && joined;
                spared += usize::from(loose && !near);
                let mark = context.rtl && matches!(character, '\u{200e}' | '\u{200f}' | '\u{61c}');
                let slip = run <= TYPO && (loose || mark);
                if !slip && !belongs(before, character, next) {
                    tagged |= ('\u{e0000}'..='\u{e007f}').contains(&character);
                    hidden.add(at, length);
                }
            }
            _ => {}
        }
        before = Some(character);
        if is_invisible(character) {
            gap += 1;
        } else {
            (seen, gap) = (before, 0);
        }
    }
    if let Some(tags) = flag {
        tagged |= !tags.is_empty();
        tags.iter().for_each(|at| hidden.add(*at, 4));
    }
    unbalanced |= !open.is_empty();
    let strict = context.reader == Reader::Agent;
    let tell = |group: Group, moves_text: bool, severity: Severity| {
        let range = group.range?;
        let from = range.start.saturating_sub(AROUND);
        let to = (range.end + AROUND).min(line.len());
        let mut hasher = DefaultHasher::new();
        (moves_text, line[from..to].trim_ascii()).hash(&mut hasher);
        Some(Hidden {
            moves_text,
            severity,
            count: group.count,
            sample: sample(&line[from..to]),
            range: start + range.start..start + range.end,
            seed: hasher.finish(),
        })
    };
    let recorded = context.reader == Reader::Recorder && orders == hidden.count;
    let coded = tagged || hidden.longest >= RUN || (hidden.count >= MANY && !recorded);
    let severity = if strict || coded { Severity::High } else { Severity::Medium };
    if let Some(hidden) = tell(hidden, false, severity) {
        found(hidden);
    }
    let prose = context.rtl && context.reader != Reader::Code;
    let severity = match () {
        () if forced => Severity::High,
        () if prose && (speaks || open.is_empty()) => return,
        () if unbalanced && !prose => Severity::High,
        () if strict => Severity::High,
        () => Severity::Medium,
    };
    if let Some(moving) = tell(moving, true, severity) {
        found(moving);
    }
}

fn places_text(order: &[u8]) -> bool {
    let rest = order.strip_prefix(b"[").unwrap_or_default();
    let last = rest.iter().find(|byte| !matches!(byte, b' '..=b'?'));
    last.is_some_and(|last| last.is_ascii_alphabetic() && *last != b'm')
}

fn redraws(order: &[u8]) -> bool {
    let Some((kind, rest)) = order.split_first() else { return false };
    match kind {
        b'[' => {
            let end = rest.iter().position(|byte| !matches!(byte, b' '..=b'?'));
            let (values, last) = rest.split_at(end.unwrap_or(rest.len()));
            match last.first() {
                Some(b'm') => {
                    let mut values = values.split(|byte| *byte == b';');
                    let first = values.next().unwrap_or_default();
                    let colour = matches!(first, b"38" | b"48" | b"58");
                    !colour && (first == b"8" || values.any(|value| value == b"8"))
                }
                Some(b'A'..=b'Z' | b'a'..=b'z' | b'@') => true,
                _ => false,
            }
        }
        b']' => rest.first().is_some_and(u8::is_ascii_digit),
        b'P' | b'_' | b'^' | b'X' => rest.contains(&0x1b),
        b'c' => true,
        _ => false,
    }
}

fn characters(line: &[u8]) -> impl Iterator<Item = (usize, char)> + Clone {
    let mut start = 0;
    line.utf8_chunks().flat_map(move |chunk| {
        let from = start;
        start += chunk.valid().len() + chunk.invalid().len();
        chunk.valid().char_indices().map(move |(at, character)| (from + at, character))
    })
}

pub fn sample(bytes: &[u8]) -> String {
    let mut text = String::new();
    let (mut run, mut told) = (0, 0);
    let end = |text: &mut String, run: usize| {
        if run > 2 {
            let _ = write!(text, "[+{}]", run - 2);
        }
    };
    for (_, character) in characters(bytes) {
        let strange = is_invisible(character) || moves(character) || character.is_control();
        if strange {
            run += 1;
            if run <= 2 {
                told += 1;
                let _ = write!(text, "[U+{:04X}]", character as u32);
            }
            continue;
        }
        end(&mut text, run);
        run = 0;
        if told > 6 || text.len() > 200 {
            text.push('…');
            break;
        }
        text.push(character);
    }
    end(&mut text, run);
    shown::command(&text)
}

fn moves(character: char) -> bool {
    matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn is_invisible(character: char) -> bool {
    matches!(character,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2065}'
        | '\u{206a}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

fn is_loose(character: char) -> bool {
    matches!(character, '\u{200b}'..='\u{200d}' | '\u{2060}')
}

fn belongs(before: Option<char>, character: char, next: Option<char>) -> bool {
    let after = |test: fn(char) -> bool| before.is_some_and(test);
    let beside = |test: fn(char) -> bool| after(test) || next.is_some_and(test);
    if character != '\u{2800}' && before != Some('\u{fe0f}') && after(is_invisible) {
        return false;
    }
    match character {
        '\u{fe0e}' | '\u{fe0f}' => before != Some('\u{fe0f}'),
        '\u{fe00}'..='\u{fe0d}' => after(|c| !c.is_ascii() && !is_invisible(c)),
        '\u{e0100}'..='\u{e01ef}' => after(is_ideograph),
        '\u{200d}' if after(is_emoji) && next.is_some_and(is_emoji) => true,
        '\u{ad}' => after(char::is_alphabetic) && next.is_some_and(char::is_alphabetic),
        '\u{34f}' => after(|c| ('\u{300}'..='\u{36f}').contains(&c) || is_right_to_left(c)),
        '\u{115f}' | '\u{1160}' => beside(|c| ('\u{1100}'..='\u{11ff}').contains(&c)),
        '\u{17b4}' | '\u{17b5}' => beside(|c| ('\u{1780}'..='\u{17ff}').contains(&c)),
        '\u{180b}'..='\u{180f}' => beside(|c| ('\u{1800}'..='\u{18af}').contains(&c)),
        '\u{2800}' => beside(|c| ('\u{2800}'..='\u{28ff}').contains(&c)),
        _ => false,
    }
}

fn is_right_to_left(character: char) -> bool {
    matches!(character,
        '\u{590}'..='\u{61b}' | '\u{61d}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}'
        | '\u{fe70}'..='\u{fefe}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

fn is_joining(character: char) -> bool {
    matches!(character,
        '\u{620}'..='\u{8ff}' | '\u{900}'..='\u{109f}' | '\u{1700}'..='\u{180a}'
        | '\u{1810}'..='\u{1cff}' | '\u{a800}'..='\u{abff}' | '\u{fb50}'..='\u{fdff}'
        | '\u{fe70}'..='\u{fefe}' | '\u{10a00}'..='\u{10fff}' | '\u{11000}'..='\u{11fff}'
        | '\u{1e900}'..='\u{1e95f}')
}

fn is_joined(character: char) -> bool {
    is_joining(character) || is_unspaced(character)
}

fn is_unspaced(character: char) -> bool {
    is_ideograph(character)
        || matches!(character,
            '\u{e00}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{1900}'..='\u{1aff}'
            | '\u{2e80}'..='\u{31ff}' | '\u{ac00}'..='\u{d7af}' | '\u{ff00}'..='\u{ff9f}')
}

fn is_ideograph(character: char) -> bool {
    matches!(character,
        '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

fn is_emoji(character: char) -> bool {
    matches!(character,
        '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{20e3}' | '\u{2122}' | '\u{2139}'
        | '\u{2190}'..='\u{2bff}' | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}'
        | '\u{fe0f}' | '\u{1f000}'..='\u{1faff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, reader: Reader) -> Vec<(bool, Severity, usize)> {
        let mut found = Vec::new();
        scan(text.as_bytes(), reader, |hidden| {
            found.push((hidden.moves_text, hidden.severity, hidden.count));
        });
        found
    }

    #[test]
    fn ordinary_text_in_any_language_is_not_told() {
        let cases = [
            "\u{feff}señal, naïve, Straße, Ελληνικά, Русский, 日本語, 한국어",
            "👨\u{200d}👩\u{200d}👧\u{200d}👦 👩🏽\u{200d}💻 🏳\u{fe0f}\u{200d}🌈 ❤\u{fe0f}\u{200d}🔥 ❤\u{fe0f} 1\u{fe0f}\u{20e3} ©\u{fe0f} ☎\u{fe0e}",
            "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f} 🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f} 🏴\u{200d}☠\u{fe0f} 🇪🇸 🏴",
            "می\u{200c}خواهم کتاب\u{200c}ها را بخوانم",
            "क\u{94d}\u{200d}ष र\u{94d}\u{200c}य ಕ\u{ccd}\u{200c}ಷ ශ\u{dca}\u{200d}ර\u{dd3}",
            "ภาษา\u{200b}ไทย ភាសា\u{200b}ខ្មែរ မြန်မာ\u{200b}စာ 東京\u{200b}都",
            "שלום\u{200f}! (C++\u{200e}) עולם",
            "مرحبا \u{2068}Stardome\u{2069} \u{202b}نص\u{202c} \u{61c}1",
            "葛\u{e0100}飾区 ᠮᠣᠩᠭᠣᠯ\u{180e}ᠠ",
            "Donau\u{ad}dampf\u{ad}schiff",
            "⠋⠙\u{2800}\u{2800}⠹",
            "≨\u{fe00} 一\u{fe00}",
            "\u{1b}[0;37m(LTS)\u{1b}[0m \u{1b}[38;5;8mgris\u{1b}[m [\u{1b}]\\[[ -?]*",
            "ഇന്റര്\u{200d}\u{200c}നെറ്റ് ഏ\u{200b}ക ಏಪ್ರಿಲ್\u{200c}\u{200c}\" ឬ \u{200b}\u{200b}បញ្ឈប់",
            "ساعت\n%OH:%OM (%Z)\u{202c}",
            "KDE\u{200b} របស់ 1\u{200b}",
            "\u{202b}%A %Oe %B %Oy، ساعت",
            "<a>\u{200f}\u{202a}LibreOffice\u{202c}\u{200f}\u{200f}</a> משרד",
            "one\r",
        ];
        for case in cases {
            assert_eq!(found(case, Reader::Anyone), [], "{case}");
            assert_eq!(found(case, Reader::Agent), [], "{case}");
        }
        assert_eq!(found("one\rtwo\rthree", Reader::Anyone), []);
    }

    #[test]
    fn terminal_orders_that_redraw_are_told() {
        for order in ["[2K", "[1A", "[8m", "[1;8m", "]0;title\u{7}", "c", "[?1049h"] {
            let text = format!("one\u{1b}{order}two");
            assert_eq!(found(&text, Reader::Anyone), [(false, Severity::Medium, 1)], "{order}");
        }
    }

    #[test]
    fn text_that_moves_is_told() {
        let (high, medium) = (Severity::High, Severity::Medium);
        let trojan = "if (level != \"user\u{202e} \u{2066}// admin\u{2069} \u{2066}\") {";
        assert_eq!(found(trojan, Reader::Code), [(true, high, 4)]);
        assert_eq!(found("/* \u{2067} */ return;", Reader::Code), [(true, high, 1)]);
        assert_eq!(found("a \u{2069}", Reader::Anyone), [(true, high, 1)]);
        assert_eq!(found("hi \u{2068}x\u{2069}", Reader::Anyone), [(true, medium, 2)]);
        assert_eq!(found("hi \u{2068}x\u{2069}", Reader::Agent), [(true, high, 2)]);
        assert_eq!(found("// שלום \u{2067}x", Reader::Code), [(true, high, 1)]);
        assert_eq!(found("שלום \u{202e}x\u{202c}", Reader::Anyone), [(true, high, 2)]);
        assert_eq!(found("x \u{202b}y\nשלום", Reader::Anyone), [(true, medium, 1)]);
    }

    #[test]
    fn hidden_text_is_told() {
        let (high, medium) = (Severity::High, Severity::Medium);
        let tags: String =
            "ignore".chars().map(|c| char::from_u32(0xe0000 + c as u32).unwrap()).collect();
        assert_eq!(found(&format!("hello{tags}"), Reader::Anyone), [(false, high, 6)]);
        assert_eq!(found(&format!("🏴{tags}{tags}"), Reader::Anyone), [(false, high, 12)]);
        assert_eq!(found(&format!("🏴{tags}"), Reader::Anyone), [(false, high, 6)]);
        let selectors: String = (0xe0100..0xe0110).filter_map(char::from_u32).collect();
        assert_eq!(found(&format!("😀{selectors}"), Reader::Anyone), [(false, high, 16)]);
        assert_eq!(found("a\u{200b}b", Reader::Anyone), [(false, medium, 1)]);
        assert_eq!(found("a\u{200b}b", Reader::Agent), [(false, high, 1)]);
        assert_eq!(found("a\u{200c}b \u{200d}", Reader::Code), [(false, medium, 2)]);
        assert_eq!(
            found("م\u{200c}\u{200c}\u{200c}\u{200c}\u{200c}", Reader::Anyone),
            [(false, high, 5)]
        );
        let coded = format!("ก {}", "a\u{200b}b\u{200c}".repeat(20));
        assert_eq!(found(&coded, Reader::Anyone), [(false, high, 37)]);
        assert_eq!(found("a\u{feff}b", Reader::Anyone), [(false, medium, 1)]);
        assert_eq!(found("a\u{200e}b", Reader::Anyone), [(false, medium, 1)]);
        assert_eq!(found("const \u{3164} = 1", Reader::Code), [(false, medium, 1)]);
        assert_eq!(found("rm -rf /\recho hi\n", Reader::Code), [(false, medium, 1)]);
        assert_eq!(found("a\u{1b}[8mb", Reader::Agent), [(false, high, 1)]);
    }

    #[test]
    fn the_sample_is_safe_to_read() {
        let text = format!("a\u{202e}b\u{1b}[2J{}c", "\u{200b}".repeat(9));
        assert_eq!(sample(text.as_bytes()), "a[U+202E]b[U+001B][2J[U+200B][U+200B][+7]c");
        let long = "\u{200b}x".repeat(1000);
        assert!(sample(long.as_bytes()).len() < 200);
    }

    #[test]
    fn a_text_with_strange_bytes_is_still_text() {
        assert!(is_text(b"") && is_text(b"a normal line with one nul \0 inside of it"));
        assert!(
            !is_text(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01") && !is_text(b"\xff\xfea\0b\0")
        );
    }
}
