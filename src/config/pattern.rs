use crate::content::RepoPath;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern(Vec<Vec<u8>>);

impl Pattern {
    pub fn new(text: &str) -> Option<Self> {
        let text = text.strip_suffix('/').unwrap_or(text);
        let parts: Vec<_> = text.split('/').map(|part| part.as_bytes().to_vec()).collect();
        let plain = !text.contains(['\\', '?', '[', ']', '{', '}', '!']);
        let inside = parts.iter().all(|part| !matches!(&part[..], b"" | b"." | b".."));
        (plain && inside).then_some(Self(parts))
    }

    pub fn covers(&self, path: &RepoPath) -> bool {
        let mut reached = vec![false; self.0.len() + 1];
        reached[0] = true;
        self.jump(&mut reached);
        for name in path.as_bytes().split(|byte| *byte == b'/') {
            if reached[self.0.len()] {
                return true;
            }
            let mut next = vec![false; reached.len()];
            for (at, part) in self.0.iter().enumerate().filter(|(at, _)| reached[*at]) {
                if part == b"**" {
                    next[at] = true;
                } else if fits(part, name) {
                    next[at + 1] = true;
                }
            }
            reached = next;
            self.jump(&mut reached);
        }
        reached[self.0.len()]
    }

    fn jump(&self, reached: &mut [bool]) {
        for (at, part) in self.0.iter().enumerate() {
            reached[at + 1] |= reached[at] && part == b"**";
        }
    }
}

fn fits(part: &[u8], name: &[u8]) -> bool {
    let (mut at, mut from, mut star) = (0, 0, None);
    while from < name.len() {
        if part.get(at) == Some(&b'*') {
            star = Some((at, from));
            at += 1;
        } else if part.get(at) == Some(&name[from]) {
            at += 1;
            from += 1;
        } else if let Some((place, taken)) = star {
            star = Some((place, taken + 1));
            at = place + 1;
            from = taken + 1;
        } else {
            return false;
        }
    }
    part[at..].iter().all(|byte| *byte == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_covers_a_folder_and_what_it_holds() {
        let cases = [
            ("vendor", "vendor/a/b.rs", true),
            ("vendor/", "vendor/a.rs", true),
            ("vendor/**", "vendor/a/b.rs", true),
            ("vendor", "src/vendor/a.rs", false),
            ("vendor", "vendored/a.rs", false),
            ("**/vendor", "src/vendor/a.rs", true),
            ("**/vendor", "vendor/a.rs", true),
            ("**/*.test.js", "a/b/c.test.js", true),
            ("**/*.test.js", "a/b/c.test.jsx", false),
            ("src/*/gen", "src/a/gen/x.rs", true),
            ("src/*/gen", "src/a/b/gen/x.rs", false),
            ("src/**/gen/*.rs", "src/a/b/gen/x.rs", true),
            ("src/**/gen/*.rs", "src/gen/x.rs", true),
            ("a*b*c", "aXbYbZc", true),
            ("a*b*c", "aXbYbZ", false),
            ("**", "a", true),
        ];
        for (pattern, path, covers) in cases {
            let found = Pattern::new(pattern).unwrap().covers(&RepoPath::new(path));
            assert_eq!(found, covers, "{pattern} {path}");
        }
    }

    #[test]
    fn a_pattern_that_would_never_match_is_refused() {
        for wrong in ["", "/", "/src", "./src", "../a", "a//b", "a\\b", "!a", "a?", "[ab]", "{a,b}"]
        {
            assert_eq!(Pattern::new(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_long_pattern_does_not_explode() {
        let pattern = Pattern::new(&"**/*a*a*a*/".repeat(500)).unwrap();
        assert!(!pattern.covers(&RepoPath::new("aab/".repeat(800))));
    }
}
