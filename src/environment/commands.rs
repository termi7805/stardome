use std::ops::Range;

use super::{Danger, Fact};
use crate::weakened::{Mark, Pattern, quote};

const LONGEST: usize = 8000;

static PIPED: Pattern = Pattern::new(
    r"\b(curl|wget)\b[^|;&]{0,600}\|\s*(sudo\s+(-\S+\s+|\w+=\S+\s+)*)?(/\S*/)?(env\s+)?(ba|z|da|k)?sh\b|\b(curl|wget)\b[^|;&]{0,600}\|\s*(sudo\s+)?(/\S*/)?(python[\d.]*|node|perl|ruby|php)\s*(-\s*)?($|[;&|])|\b(ba|z|da)?sh\s+(-c\s+)?['\x22]?(<\(|\$\()\s*(curl|wget)\b|\b(irm|iwr|Invoke-WebRequest|Invoke-RestMethod)\b[^|;]{0,300}\|\s*(iex|Invoke-Expression)\b",
);
static SAID: Pattern =
    Pattern::new(r"^\s*(@|-\s+)?(echo|printf|log\w*|info|warn|error|die|print)\b");
static PLAIN: Pattern = Pattern::new(r"\bhttp://([\w.-]+)");
static LOCAL: Pattern = Pattern::new(
    r"//(localhost|127\.|0\.0\.0\.0|\[::1\]|host\.docker\.internal|\$|10\.|192\.168\.|[\w-]+[:/])",
);
static UNCHECKED: Pattern = Pattern::new(
    r"\bcurl\s([^|;&]{0,400}\s)?(--insecure|-[a-zA-Z]{0,6}k[a-zA-Z]{0,6})(\s|$)|\bwget\s[^|;&]{0,400}--no-check-certificate\b",
);
static SETTINGS: Pattern = Pattern::new(
    r"\bGIT_SSL_NO_VERIFY['\x22]?\s*[=: ]\s*['\x22]?(1|true)\b|\bhttp\.sslVerify['\x22]?[= ]+['\x22]?(false|0)\b|\bstrict-ssl['\x22]?\s*[= ]\s*['\x22]?false\b|\bNODE_TLS_REJECT_UNAUTHORIZED['\x22]?\s*[=: ]\s*['\x22]?0\b|\bPYTHONHTTPSVERIFY['\x22]?\s*[=: ]\s*['\x22]?0\b|\s--(allow-unauthenticated|force-yes|nogpgcheck|no-gpg-checks?)\b|\bANSIBLE_HOST_KEY_CHECKING['\x22]?\s*[=: ]\s*['\x22]?(0|false|no)\b",
);
static HOST: Pattern = Pattern::new(r"\bStrictHostKeyChecking[= ]+['\x22]?no\b");
static MODE: Pattern = Pattern::new(
    r"\bchmod\s+(-\S+\s+|--\S+\s+)*(0?777|0?666|a\+w|a\+rwx?|o\+w|o\+rwx?|ugo\+rwx?)\s+\S+|--chmod=0?(777|666)\b",
);
static SETUID: Pattern = Pattern::new(r"\bchmod\s+(-\S+\s+)*([ug]*\+s|[46]7\d\d)\s+\S+");
static SUDO: Pattern = Pattern::new(r"\bNOPASSWD\s*:\s*\S+");

pub fn read(text: &str, line: Range<usize>, marks: &mut Vec<Mark<Fact>>) {
    let bytes = &text.as_bytes()[line.clone()];
    let mut add = |danger: Danger, range: Range<usize>, serious: bool| {
        let found = &bytes[range.clone()];
        let shown = match danger {
            Danger::Piped | Danger::Unchecked => String::new(),
            _ => quote(found),
        };
        let fact = Fact::Command { danger, what: shown, serious };
        let range = line.start + range.start..line.start + range.end;
        marks.push(Mark::new(fact, &format!("{danger:?}"), found, range));
    };
    let mut piped = false;
    let is_said = SAID.is_in(bytes);
    for range in PIPED.all(bytes).filter(|_| !is_said) {
        let found = &bytes[range.clone()];
        let plain = PLAIN.is_in(found) && !LOCAL.is_in(found);
        piped = true;
        add(Danger::Piped, range, plain || UNCHECKED.is_in(found));
    }
    for range in UNCHECKED.all(bytes) {
        if !piped && !is_said && !LOCAL.is_in(bytes) {
            add(Danger::Unchecked, range, false);
        }
    }
    let rest = [
        (&SETTINGS, Danger::Setting),
        (&HOST, Danger::Host),
        (&MODE, Danger::Mode),
        (&SETUID, Danger::Setuid),
        (&SUDO, Danger::Sudo),
    ];
    for (pattern, danger) in rest {
        for range in pattern.all(bytes) {
            add(danger, range, false);
        }
    }
}

pub fn lines(text: &str) -> Vec<Range<usize>> {
    let mut lines: Vec<Range<usize>> = Vec::new();
    let (mut start, mut open) = (0, false);
    for whole in text.split_inclusive('\n') {
        let from = start;
        start += whole.len();
        let body = whole.trim();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        let begin = from + whole.len() - whole.trim_start().len();
        let end = begin + body.len();
        match lines.last_mut().filter(|last| open && end - last.start <= LONGEST) {
            Some(last) => last.end = end,
            None => lines.push(begin..end),
        }
        open = body.ends_with('\\');
    }
    lines
}
