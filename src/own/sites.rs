use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4, TcpStream, ToSocketAddrs};
use std::time::Duration;

use super::sandbox::own_addresses;

pub const PORT: u16 = 443;
const SHOWN: usize = 5;
const LONGEST: usize = 60;
const LARGEST_RECORD: usize = 16 << 10;
const LARGEST_HELLO: usize = 64 << 10;
const HANDSHAKE: u8 = 22;
const CLIENT_HELLO: u8 = 1;
const SERVER_NAME: u16 = 0;
const ENCRYPTED_NAMES: [u16; 2] = [0xfe0d, 0xffce];
const NARROWEST_ROUTE: u32 = 8;
const NOT_PUBLIC: [([u8; 4], u32); 16] = [
    ([0, 0, 0, 0], 8),
    ([10, 0, 0, 0], 8),
    ([100, 64, 0, 0], 10),
    ([127, 0, 0, 0], 8),
    ([169, 254, 0, 0], 16),
    ([172, 16, 0, 0], 12),
    ([192, 0, 0, 0], 24),
    ([192, 0, 2, 0], 24),
    ([192, 31, 196, 0], 24),
    ([192, 88, 99, 0], 24),
    ([192, 168, 0, 0], 16),
    ([192, 175, 48, 0], 24),
    ([198, 18, 0, 0], 15),
    ([198, 51, 100, 0], 24),
    ([203, 0, 113, 0], 24),
    ([224, 0, 0, 0], 3),
];

pub trait Outside: Send + Sync {
    fn addresses(&self, name: &str) -> io::Result<Vec<IpAddr>>;
    fn connect(&self, address: SocketAddrV4, limit: Duration) -> io::Result<TcpStream>;
}

pub struct Internet;

impl Outside for Internet {
    fn addresses(&self, name: &str) -> io::Result<Vec<IpAddr>> {
        let found = (format!("{name}."), PORT).to_socket_addrs()?;
        Ok(found.map(|address| address.ip()).collect())
    }

    fn connect(&self, address: SocketAddrV4, limit: Duration) -> io::Result<TcpStream> {
        TcpStream::connect_timeout(&address.into(), limit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NotListed,
    NotSecure,
    Nearby,
    OtherName,
    HiddenName,
    Odd,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    pub seen: Vec<(String, Why)>,
    pub more: usize,
}

impl Refused {
    pub fn add(&mut self, name: &str, why: Why) {
        let left_out = name.chars().count().saturating_sub(LONGEST);
        let end = name.chars().skip(left_out);
        let mark = (left_out > 0).then_some('…');
        let new = (mark.into_iter().chain(end).collect(), why);
        if self.seen.contains(&new) {
            return;
        }
        match self.seen.len() < SHOWN {
            true => self.seen.push(new),
            false => self.more = self.more.saturating_add(1),
        }
    }
}

fn is_within(address: Ipv4Addr, net: Ipv4Addr, prefix: u32) -> bool {
    let mask = u32::MAX.checked_shl(32 - prefix).unwrap_or(0);
    address.to_bits() & mask == net.to_bits() & mask
}

pub struct Near {
    own: Vec<Ipv4Addr>,
    links: Vec<(Ipv4Addr, u32)>,
}

impl Near {
    pub fn read() -> io::Result<Self> {
        let read = std::fs::read_to_string;
        Self::parse(&read("/proc/net/fib_trie")?, &read("/proc/net/route")?)
            .ok_or_else(|| io::ErrorKind::InvalidData.into())
    }

    fn parse(table: &str, routes: &str) -> Option<Self> {
        let own = own_addresses(table).iter().filter_map(|one| one.parse().ok()).collect();
        let mut links = Vec::new();
        for line in routes.lines().skip(1) {
            let fields: Vec<_> = line.split_whitespace().collect();
            let address = |at: usize| {
                let bits = u32::from_str_radix(fields.get(at)?, 16).ok()?;
                Some(Ipv4Addr::from(bits.to_ne_bytes()))
            };
            let (net, gateway, mask) = (address(1)?, address(2)?, address(7)?);
            let prefix = mask.to_bits().leading_ones();
            if gateway.is_unspecified() && prefix >= NARROWEST_ROUTE {
                links.push((net, prefix));
            }
        }
        Some(Self { own, links })
    }

    pub fn is_far(&self, address: Ipv4Addr) -> bool {
        let mut apart = NOT_PUBLIC.iter().map(|(net, prefix)| (Ipv4Addr::from(*net), *prefix));
        let mut links = self.links.iter().copied();
        let is_in = |(net, prefix)| is_within(address, net, prefix);
        !apart.any(is_in) && !links.any(is_in) && !self.own.contains(&address)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Tunnel(String, u16),
    Plain(String),
    Odd,
}

pub fn asked(line: &str) -> Asked {
    let parts: Vec<_> = line.trim_end_matches(['\r', '\n']).split(' ').collect();
    let [method, target, version] = parts[..] else { return Asked::Odd };
    if !version.starts_with("HTTP/1.") {
        return Asked::Odd;
    }
    if method == "CONNECT" {
        let parts = target.rsplit_once(':');
        let parts = parts.and_then(|(host, port)| Some((host, port.parse().ok()?)));
        let fits = |host: &str| !host.is_empty() && !host.contains(['/', '@', '?', '#']);
        return match parts.filter(|(host, _)| fits(host)) {
            Some((host, port)) => Asked::Tunnel(host.to_ascii_lowercase(), port),
            None => Asked::Odd,
        };
    }
    let Some((_, rest)) = target.split_once("://") else { return Asked::Odd };
    let place = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let place = place.rsplit_once('@').map_or(place, |(_, place)| place);
    match place.is_empty() {
        true => Asked::Odd,
        false => Asked::Plain(place.to_ascii_lowercase()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hello {
    Named(String),
    Unnamed,
    NotSecure,
}

struct Parts<'a>(&'a [u8]);

impl<'a> Parts<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self, width: usize) -> Option<usize> {
        Some(self.take(width)?.iter().fold(0, |sum, byte| sum << 8 | usize::from(*byte)))
    }

    fn sized(&mut self, width: usize) -> Option<Self> {
        let count = self.number(width)?;
        self.take(count).map(Self)
    }
}

pub fn hello(from: &mut impl Read) -> io::Result<(Vec<u8>, Hello)> {
    let (mut raw, mut body) = (Vec::new(), Vec::new());
    loop {
        let mut head = [0; 5];
        from.read_exact(&mut head)?;
        let size = usize::from(u16::from_be_bytes([head[3], head[4]]));
        if head[0] != HANDSHAKE || head[1] != 3 || size == 0 || size > LARGEST_RECORD {
            return Ok((raw, Hello::NotSecure));
        }
        let start = body.len();
        body.resize(start + size, 0);
        from.read_exact(&mut body[start..])?;
        raw.extend_from_slice(&head);
        raw.extend_from_slice(&body[start..]);
        if body[0] != CLIENT_HELLO {
            return Ok((raw, Hello::NotSecure));
        }
        let Some(count) = Parts(&body[1..]).number(3) else { continue };
        if count > LARGEST_HELLO || body.len() > count + 4 {
            return Ok((raw, Hello::NotSecure));
        }
        if body.len() == count + 4 {
            let name = named(&body[4..]);
            return Ok((raw, name.map_or(Hello::Unnamed, Hello::Named)));
        }
    }
}

fn named(body: &[u8]) -> Option<String> {
    let mut parts = Parts(body);
    parts.take(2 + 32)?;
    parts.sized(1)?;
    parts.sized(2)?;
    parts.sized(1)?;
    let mut extensions = parts.sized(2).filter(|_| parts.0.is_empty())?;
    let mut name = None;
    while !extensions.0.is_empty() {
        let kind = extensions.number(2)? as u16;
        let mut data = extensions.sized(2)?;
        if ENCRYPTED_NAMES.contains(&kind) || (kind == SERVER_NAME && name.is_some()) {
            return None;
        }
        if kind == SERVER_NAME {
            let mut list = data.sized(2).filter(|_| data.0.is_empty())?;
            let is_host = list.number(1)? == 0;
            let host = list.sized(2).filter(|_| is_host && list.0.is_empty())?;
            name = Some(String::from_utf8_lossy(host.0).to_ascii_lowercase());
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTES: &str = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n";

    fn near(routes: &str, table: &str) -> Near {
        Near::parse(table, &format!("{ROUTES}{routes}")).unwrap()
    }

    fn route(net: [u8; 4], gateway: [u8; 4], mask: [u8; 4]) -> String {
        let hex = |one| format!("{:08X}", u32::from_ne_bytes(one));
        format!("eth0\t{}\t{}\t0003\t0\t0\t0\t{}\n", hex(net), hex(gateway), hex(mask))
    }

    #[test]
    fn only_public_addresses_that_are_not_ours_are_far() {
        let link = route([5, 6, 7, 0], [0; 4], [255, 255, 255, 0]);
        let through = route([8, 8, 0, 0], [5, 6, 7, 1], [255, 255, 0, 0]);
        let device = route([0; 4], [0; 4], [0; 4]);
        let table = "  |-- 9.9.9.8\n     /32 host LOCAL\n";
        let near = near(&format!("{link}{through}{device}"), table);
        for close in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "127.9.9.9",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.1",
            "203.0.113.9",
            "224.0.0.1",
            "239.1.1.1",
            "240.0.0.1",
            "255.255.255.255",
            "5.6.7.8",
            "9.9.9.8",
        ] {
            assert!(!near.is_far(close.parse().unwrap()), "{close}");
        }
        for far in ["1.1.1.1", "8.8.8.8", "9.9.9.9", "100.63.0.1", "172.32.0.1", "93.184.216.34"] {
            assert!(near.is_far(far.parse().unwrap()), "{far}");
        }
        assert!(Near::parse("", &format!("{ROUTES}eth0 odd")).is_none());
        #[cfg(target_os = "linux")]
        assert!(Near::read().is_ok());
    }

    #[test]
    fn a_request_gives_its_place_and_nothing_else() {
        let tunnel = |host: &str, port| Asked::Tunnel(host.to_string(), port);
        for (line, expected) in [
            ("CONNECT API.example.com:443 HTTP/1.1\r\n", tunnel("api.example.com", 443)),
            ("CONNECT 1.1.1.1:53 HTTP/1.0\r\n", tunnel("1.1.1.1", 53)),
            ("CONNECT [::1]:443 HTTP/1.1\r\n", tunnel("[::1]", 443)),
            ("CONNECT api.example.com.:443 HTTP/1.1\r\n", tunnel("api.example.com.", 443)),
            ("CONNECT a/b:443 HTTP/1.1\r\n", Asked::Odd),
            ("CONNECT me:key@a.com:443 HTTP/1.1\r\n", Asked::Odd),
            ("CONNECT a.com HTTP/1.1\r\n", Asked::Odd),
            ("CONNECT a.com:99999 HTTP/1.1\r\n", Asked::Odd),
            ("CONNECT a.com:443\r\n", Asked::Odd),
            ("CONNECT  a.com:443 HTTP/1.1\r\n", Asked::Odd),
            ("GET http://me:key@A.com/code?x=1 HTTP/1.1\r\n", Asked::Plain("a.com".into())),
            ("GET / HTTP/1.1\r\n", Asked::Odd),
            ("", Asked::Odd),
        ] {
            assert_eq!(asked(line), expected, "{line}");
        }
    }

    fn sized(width: usize, bytes: &[u8]) -> Vec<u8> {
        let count = (bytes.len() as u32).to_be_bytes();
        [&count[4 - width..], bytes].concat()
    }

    fn name(host: &str) -> (u16, Vec<u8>) {
        (0, sized(2, &[&[0][..], &sized(2, host.as_bytes())].concat()))
    }

    fn message(extensions: &[(u16, Vec<u8>)]) -> Vec<u8> {
        let one =
            |(kind, data): &(u16, Vec<u8>)| [&kind.to_be_bytes()[..], &sized(2, data)].concat();
        let extensions: Vec<u8> = extensions.iter().flat_map(one).collect();
        let body =
            [&[3; 34][..], &[0], &sized(2, &[1, 2]), &sized(1, &[0]), &sized(2, &extensions)];
        [&[1][..], &sized(3, &body.concat())].concat()
    }

    fn records(message: &[u8], size: usize) -> Vec<u8> {
        let one = |part: &[u8]| [&[22, 3, 1][..], &sized(2, part)].concat();
        message.chunks(size).flat_map(one).collect()
    }

    fn read(bytes: &[u8]) -> Hello {
        hello(&mut &bytes[..]).unwrap().1
    }

    #[test]
    fn the_name_of_the_connection_is_read_also_in_pieces() {
        let whole = message(&[(43, vec![2, 3, 4]), name("API.example.com")]);
        for size in [1, 3, 50, 16000] {
            let bytes = [&records(&whole, size)[..], b"later"].concat();
            let (raw, found) = hello(&mut &bytes[..]).unwrap();
            assert_eq!(found, Hello::Named("api.example.com".into()), "{size}");
            assert_eq!([&raw[..], b"later"].concat(), bytes);
        }
    }

    #[test]
    fn a_hidden_missing_or_double_name_is_not_a_name() {
        let two = [&[0][..], &sized(2, b"a.com"), &[0], &sized(2, b"b.com")].concat();
        for extensions in [
            vec![],
            vec![(43, vec![])],
            vec![name("a.com"), name("b.com")],
            vec![(0, sized(2, &two))],
            vec![(0, vec![9, 9])],
            vec![name("a.com"), (0xfe0d, vec![0])],
            vec![(0xfe0d, vec![0]), name("a.com")],
        ] {
            let found = read(&records(&message(&extensions), 16000));
            assert_eq!(found, Hello::Unnamed, "{extensions:?}");
        }
    }

    #[test]
    fn anything_that_is_not_the_start_of_https_is_told_apart() {
        for bytes in [
            &b"GET / HTTP/1.1\r\n\r\n"[..],
            b"SSH-2.0-x\r\n",
            &[22, 3, 1, 0, 0],
            &[22, 3, 1, 255, 255],
            &[22, 3, 1, 0, 1, 2],
            &[23, 3, 3, 0, 1, 1],
            &[22, 3, 1, 0, 4, 1, 255, 255, 255],
        ] {
            assert_eq!(read(bytes), Hello::NotSecure, "{bytes:?}");
        }
        let more = [&message(&[name("a.com")])[..], &[1]].concat();
        assert_eq!(read(&records(&more, 16000)), Hello::NotSecure);
        assert!(hello(&mut &[22, 3, 1][..]).is_err());
        let whole = records(&message(&[name("a.com")]), 16000);
        for at in 0..whole.len() {
            assert!(hello(&mut &whole[..at]).is_err(), "{at}");
            let mut odd = whole.clone();
            odd[at] ^= 0xff;
            let _ = hello(&mut &odd[..]);
        }
    }

    #[test]
    fn what_was_refused_is_short() {
        let mut refused = Refused::default();
        for number in 0..500 {
            refused.add(&format!("{}{number}", "x".repeat(5000)), Why::NotListed);
            refused.add("0.com", Why::Nearby);
        }
        assert_eq!((refused.seen.len(), refused.more), (SHOWN, 496));
        assert!(refused.seen.iter().all(|(name, _)| name.chars().count() <= LONGEST + 1));
    }
}
