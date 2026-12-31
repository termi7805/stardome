const DEVICES: [&str; 5] = ["con", "prn", "aux", "conin$", "conout$"];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub top: String,
    pub parts: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Way {
    pub place: Place,
    pub left: Vec<Place>,
}

impl Place {
    pub fn chosen(text: &str) -> Option<Self> {
        let text = text.replace('\\', "/");
        let (top, rest) = match split(&text) {
            Start::Shared(share, rest) => (share, rest),
            Start::Top(top, rest) => (top, rest),
            Start::Root(rest) => (String::new(), rest),
            Start::Relative | Start::Odd => return None,
        };
        Some(Self { top, parts: pieces(rest).map(str::to_string).collect() })
    }

    pub fn shown(&self) -> String {
        format!("{}/{}", self.top, self.parts.join("/"))
    }

    pub fn join(&self, name: &str) -> Self {
        let mut place = self.clone();
        place.parts.extend(pieces(name).map(str::to_string));
        place
    }

    pub fn parent(&self) -> Self {
        let mut place = self.clone();
        place.parts.pop();
        place
    }

    pub fn share(&self) -> Option<&str> {
        is_shared(&self.top).then_some(&self.top)
    }

    pub fn to(&self, text: &str, current: &str, chosen: &[String]) -> Option<Way> {
        let text = text.replace('\\', "/");
        let (mut place, rest) = match split(&text) {
            Start::Shared(share, _) if !chosen.contains(&share) => return None,
            Start::Odd => return None,
            Start::Shared(top, rest) | Start::Top(top, rest) => {
                (Self { top, parts: Vec::new() }, rest)
            }
            Start::Root(rest) => (Self { top: current.to_string(), parts: Vec::new() }, rest),
            Start::Relative => (self.clone(), &text[..]),
        };
        let (mut left, mut own) = (Vec::new(), 0);
        for piece in pieces(rest) {
            if piece == ".." {
                if own > 0 {
                    left.push(place.clone());
                    own -= 1;
                }
                place.parts.pop();
            } else if is_odd(piece) {
                return None;
            } else {
                place.parts.push(piece.to_string());
                own += 1;
            }
        }
        Some(Way { place, left })
    }
}

pub fn is_network(text: &str, chosen: &[String]) -> bool {
    let text = text.replace('\\', "/");
    match split(&text) {
        Start::Shared(share, _) => !chosen.contains(&share),
        Start::Odd => text.starts_with("//") || text.starts_with("/??/"),
        _ => false,
    }
}

enum Start<'a> {
    Shared(String, &'a str),
    Top(String, &'a str),
    Root(&'a str),
    Relative,
    Odd,
}

fn split(text: &str) -> Start<'_> {
    if let Some(rest) = ["//?/", "//./", "/??/"].iter().find_map(|start| text.strip_prefix(start)) {
        return device(rest);
    }
    if let Some(rest) = text.strip_prefix("//") {
        return shared(rest.trim_start_matches('/'));
    }
    if let Some(rest) = text.strip_prefix('/') {
        return Start::Root(rest);
    }
    match text.as_bytes() {
        [letter, b':', b'/', ..] if letter.is_ascii_alphabetic() => drive(text),
        [_, b':', ..] => Start::Odd,
        _ => Start::Relative,
    }
}

fn device(rest: &str) -> Start<'_> {
    if pieces(rest).any(|piece| piece == "..") {
        return Start::Odd;
    }
    if rest.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("unc/")) {
        return shared(rest[4..].trim_start_matches('/'));
    }
    match rest.as_bytes() {
        [letter, b':'] | [letter, b':', b'/', ..] if letter.is_ascii_alphabetic() => drive(rest),
        _ => {
            let (volume, rest) = rest.split_once('/').unwrap_or((rest, ""));
            let name = volume.to_ascii_lowercase();
            let inner = name.strip_prefix("volume{").and_then(|name| name.strip_suffix('}'));
            let is_volume = inner.is_some_and(|inner| {
                inner.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
            });
            if is_volume { Start::Top(format!("//?/{name}"), rest) } else { Start::Odd }
        }
    }
}

fn drive(text: &str) -> Start<'_> {
    Start::Top(text[..2].to_ascii_uppercase(), text.get(3..).unwrap_or_default())
}

fn shared(rest: &str) -> Start<'_> {
    let (server, rest) = rest.split_once('/').unwrap_or((rest, ""));
    let rest = rest.trim_start_matches('/');
    let (share, rest) = rest.split_once('/').unwrap_or((rest, ""));
    let server = server.to_lowercase();
    let server = if server == "wsl$" { "wsl.localhost" } else { &server };
    Start::Shared(format!("//{server}/{}", share.to_lowercase()), rest)
}

fn is_shared(top: &str) -> bool {
    top.starts_with("//") && !top.starts_with("//?/")
}

fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split('/').filter(|piece| !piece.is_empty() && *piece != ".")
}

fn is_odd(piece: &str) -> bool {
    let plain = piece.trim_end_matches(['.', ' ']);
    let stem = plain.split('.').next().unwrap_or_default().trim_end().to_lowercase();
    let port = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
    let is_port = port
        .is_some_and(|port| port.chars().count() == 1 && port.chars().all(|one| one.is_numeric()));
    plain.is_empty() || piece.contains([':', '\u{fffd}']) || is_port || DEVICES.contains(&&stem[..])
}
