use std::path::Path;

use super::toolbox::{Offer, Toolbox, Trouble};

pub enum Event<'a> {
    Plan { scanner: Option<u64>, offers: &'a [Offer], total: u64 },
    Progress { what: &'a str, done: u64, total: u64 },
}

pub fn download(
    toolbox: &Toolbox,
    curl: &Path,
    ecosystems: impl IntoIterator<Item = &'static str>,
    tell: &mut dyn FnMut(Event) -> bool,
) -> Result<(), Trouble> {
    let release = toolbox.release.ok_or(Trouble::Missing(super::toolbox::Missing::NoBuild))?;
    toolbox.clear_leftovers();
    let offers = ecosystems.into_iter().map(|name| toolbox.offer(curl, name));
    let offers = offers.collect::<Result<Vec<_>, _>>()?;
    let scanner = toolbox.scanner().is_err().then_some(release.size);
    let sizes = offers.iter().filter(|offer| !offer.is_current).map(|offer| offer.size);
    let total = scanner.unwrap_or_default() + sizes.sum::<u64>();
    if !tell(Event::Plan { scanner, offers: &offers, total }) {
        return Err(Trouble::Stopped);
    }
    let mut before = 0;
    if let Some(size) = scanner {
        let what = "OSV-Scanner";
        toolbox.take_scanner(curl, &mut |done| tell(Event::Progress { what, done, total }))?;
        before = size;
    }
    let is_first = !toolbox.is_set_up();
    let mut waiting = Vec::new();
    for offer in &offers {
        let what = offer.ecosystem;
        let mut watch = |done| tell(Event::Progress { what, done: before + done, total });
        let taken = toolbox.take(curl, offer, &mut watch)?;
        if !offer.is_current {
            before += offer.size;
        }
        match is_first {
            true => waiting.push(taken),
            false => toolbox.keep(taken)?,
        }
    }
    if !tell(Event::Progress { what: "", done: total, total }) {
        return Err(Trouble::Stopped);
    }
    waiting.into_iter().try_for_each(|taken| toolbox.keep(taken))
}
