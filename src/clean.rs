use std::fmt::Write;

const LONGEST: usize = 600;

pub fn text(source: &str) -> String {
    bytes(source.as_bytes())
}

pub fn bytes(source: &[u8]) -> String {
    let mut clean = String::new();
    let mut length = 0;
    for chunk in source.utf8_chunks() {
        for character in chunk.valid().chars() {
            if length == LONGEST {
                clean.push('…');
                return clean;
            }
            length += 1;
            match character {
                '\n' | '\r' | '\t' => clean.push(' '),
                character if deceives(character) => {
                    let _ = write!(clean, "\\u{{{:x}}}", character as u32);
                }
                character => clean.push(character),
            }
        }
        for byte in chunk.invalid() {
            let _ = write!(clean, "\\x{byte:02x}");
        }
    }
    clean
}

pub fn line(source: &str) -> String {
    let mut clean = String::new();
    for character in source.chars() {
        match character {
            '\t' => clean.push(character),
            character if deceives(character) => {
                let _ = write!(clean, "\\u{{{:x}}}", character as u32);
            }
            character => clean.push(character),
        }
    }
    clean + "\n"
}

pub fn path(source: &[u8]) -> String {
    let mut clean = String::new();
    for piece in source.split_inclusive(|byte| matches!(byte, b'\n' | b'\r' | b'\t')) {
        match piece.split_last() {
            Some((b'\n', rest)) => clean += &(bytes(rest) + "\\n"),
            Some((b'\r', rest)) => clean += &(bytes(rest) + "\\r"),
            Some((b'\t', rest)) => clean += &(bytes(rest) + "\\t"),
            _ => clean += &bytes(piece),
        }
    }
    let ambiguous = |character: char| {
        character.is_whitespace() || matches!(character, '"' | '\\' | '(' | ')' | ':' | ',')
    };
    if clean.is_empty() || clean.contains(ambiguous) { format!("\"{clean}\"") } else { clean }
}

pub fn deceives(character: char) -> bool {
    character.is_control()
        || matches!(character,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0d}' | '\u{feff}' | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}')
}

#[cfg(test)]
mod tests {
    #[test]
    fn nothing_from_the_repository_moves_the_cursor_or_the_reader() {
        let hostile = "a\u{1b}[2Jb\rc\nd\u{202e}e\u{200b}f\u{9b}g\u{e0041}h\u{7}";
        let expected = "a\\u{1b}[2Jb c d\\u{202e}e\\u{200b}f\\u{9b}g\\u{e0041}h\\u{7}";
        assert_eq!(super::text(hostile), expected);
    }

    #[test]
    fn ordinary_text_stays_as_it_is() {
        for ordinary in ["señal", "日本語", "ελληνικά", "עברית", "👍🏽 ❤️"]
        {
            assert_eq!(super::text(ordinary), ordinary);
        }
    }

    #[test]
    fn a_path_cannot_pass_for_something_else() {
        assert_eq!(super::path(b"src/main.rs"), "src/main.rs");
        assert_eq!(super::path(b"a.rs:1 ok"), "\"a.rs:1 ok\"");
        assert_eq!(super::path(b"a\nResultado"), "\"a\\nResultado\"");
        assert_eq!(super::path(b"\xff.rs"), "\"\\xff.rs\"");
    }

    #[test]
    fn endless_text_is_cut() {
        assert_eq!(super::text(&"a".repeat(5000)).chars().count(), super::LONGEST + 1);
    }
}
