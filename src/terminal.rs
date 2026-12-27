use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::clean;
use crate::content::Side;
use crate::findings::{Notice, Origin, Place};
use crate::module::{Finding, Severity};
use crate::outcome::{ModuleState, Outcome, Verdict};
use crate::texts::Lang;

const LISTED: usize = 20;
const SHORT: usize = 12;
const REPEATED: usize = 3;

pub fn render(outcome: &Outcome, lang: Lang, color: bool) -> String {
    let mut text = format!("{}\n\n", lang.scope(outcome));
    let paint = |code: &str, piece: &str| match color {
        true => format!("\u{1b}[{code}m{piece}\u{1b}[0m"),
        false => piece.to_string(),
    };
    let severity = |severity: Severity| {
        let code = match severity {
            Severity::High => "1;31",
            Severity::Medium => "1;33",
            Severity::Low => "1;36",
        };
        paint(code, lang.severity(severity))
    };
    let (mut ignored, dated): (Vec<_>, Vec<_>) =
        outcome.relevant().partition(|notice| notice.origin == Origin::Ignored);
    let mut groups: HashMap<_, Vec<&Notice>> = HashMap::new();
    for notice in &dated {
        groups.entry(kind(notice)).or_default().push(notice);
    }
    let mut told = HashSet::new();
    for notice in dated {
        let finding = &notice.finding;
        let alike = &groups[&kind(notice)];
        let same = |test: fn(&Notice, &Notice) -> bool| alike.iter().all(|one| test(one, notice));
        let one_text = same(|one, other| one.finding.explanation == other.finding.explanation);
        if alike.len() >= REPEATED && (one_text || finding.severity < Severity::High) {
            if told.insert(kind(notice)) {
                let (severity, rule) = (severity(finding.severity), clean::text(&finding.rule));
                let one_file =
                    same(|one, other| one.finding.location.path == other.finding.location.path);
                let path = match one_file {
                    true => format!("{}  ", finding.location.path.shown()),
                    false => String::new(),
                };
                let _ = writeln!(text, "{severity}  {path}{rule}  ×{}", alike.len());
                if one_text {
                    let _ = writeln!(text, "  {}", clean::text(&finding.explanation));
                }
                for notice in alike {
                    let place = if one_file { spot(notice) } else { place(notice) };
                    let id = &notice.fingerprint[..SHORT];
                    let explanation = match one_text {
                        true => String::new(),
                        false => format!("  {}", clean::text(&notice.finding.explanation)),
                    };
                    let _ = writeln!(text, "  {place}{explanation}  id: {id}");
                    for detail in lang.origin(notice) {
                        let _ = writeln!(text, "    {detail}");
                    }
                }
                let _ = writeln!(text, "  {}: {}\n", lang.fix(), clean::text(&finding.fix));
            }
            continue;
        }
        let severity = severity(finding.severity);
        let _ = writeln!(text, "{severity}  {}  {}", place(notice), clean::text(&finding.rule));
        for detail in lang.origin(notice) {
            let _ = writeln!(text, "  {detail}");
        }
        let _ = writeln!(text, "  {}", clean::text(&finding.explanation));
        let _ = writeln!(text, "  {}: {}", lang.fix(), clean::text(&finding.fix));
        let _ = writeln!(text, "  id: {}\n", &notice.fingerprint[..SHORT]);
    }
    if !ignored.is_empty() {
        ignored.sort_by_key(|notice| Reverse((notice.blocks(), notice.finding.severity)));
        let blocking = ignored.iter().filter(|notice| notice.blocks()).count();
        let _ = writeln!(text, "{}", lang.ignored_title(ignored.len(), blocking));
        let is_serious = |one: &&&Notice| one.blocks() || one.finding.severity == Severity::High;
        let serious = ignored.iter().filter(is_serious).count();
        let listed = ignored.len().min(serious.max(LISTED));
        for notice in &ignored[..listed] {
            let (finding, place) = (&notice.finding, place(notice));
            let severity = severity(finding.severity);
            let _ = writeln!(text, "  {severity}  {place}  {}", clean::text(&finding.rule));
            let _ = writeln!(text, "    {}", clean::text(&finding.explanation));
            for detail in lang.origin(notice) {
                let _ = writeln!(text, "    {detail}");
            }
            let _ = writeln!(text, "    id: {}", &notice.fingerprint[..SHORT]);
        }
        if ignored.len() > listed {
            let _ = writeln!(text, "  {}", lang.and_more(ignored.len() - listed));
        }
        text.push('\n');
    }
    let dismissed: Vec<_> = outcome.dismissed().collect();
    if !dismissed.is_empty() {
        let _ = writeln!(text, "{}", lang.dismissed_title(dismissed.len()));
        for notice in dismissed.iter().take(LISTED) {
            let (rule, place) = (clean::text(&notice.finding.rule), place(notice));
            let _ = writeln!(text, "  {}  {place}  {rule}", severity(notice.finding.severity));
            if let Some(dismissal) = &notice.dismissal {
                let _ = writeln!(text, "    {}", lang.dismissal(dismissal));
            }
        }
        cut(&mut text, dismissed.len(), lang);
        text.push('\n');
    }
    let leftovers = [
        (&outcome.expired, lang.expired_title(outcome.expired.len())),
        (&outcome.unmatched, lang.unmatched_title(outcome.unmatched.len())),
    ];
    for (entries, title) in leftovers.into_iter().filter(|(entries, _)| !entries.is_empty()) {
        let _ = writeln!(text, "{title}");
        for entry in entries.iter().take(LISTED) {
            let _ = writeln!(text, "  {}", lang.entry(entry));
        }
        cut(&mut text, entries.len(), lang);
        text.push('\n');
    }
    if !outcome.unreviewed.is_empty() {
        let _ = writeln!(text, "{}", lang.unreviewed_title(outcome.unreviewed.len()));
        for item in outcome.unreviewed.iter().take(LISTED) {
            let reason = lang.reason(&item.reason);
            let _ = match &item.path {
                Some(path) => writeln!(text, "  {}: {reason}", path.shown()),
                None => writeln!(text, "  {reason}"),
            };
        }
        cut(&mut text, outcome.unreviewed.len(), lang);
        text.push('\n');
    }
    if outcome.modules.is_empty() {
        let _ = writeln!(text, "{}", lang.no_modules());
    } else {
        let _ = writeln!(text, "{}:", lang.modules());
        for ModuleState { name, level, runs, failures, outside, remarks, asleep, pending } in
            &outcome.modules
        {
            let state = match failures.is_empty() {
                true if *asleep => lang.asleep().to_string(),
                true => lang.finished(*level, *runs).to_string(),
                false => failures.iter().map(|f| lang.failure(f)).collect::<Vec<_>>().join("; "),
            };
            let _ = writeln!(text, "  {}: {state}", clean::text(name));
            if !outside.is_empty() {
                let _ = writeln!(text, "    {}", lang.outside(outside, outcome.files));
            }
            if let Some(pending) = pending {
                let _ = writeln!(text, "    {}", clean::text(&pending.need.text));
            }
            for remark in remarks {
                let _ = writeln!(text, "    {}", clean::text(remark));
            }
        }
    }
    let known = outcome.notices.iter().filter(|notice| notice.new == Some(false)).count();
    if known > 0 {
        let _ = writeln!(text, "{}", lang.already_known(known));
    }
    if outcome.turned_off > 0 {
        let _ = writeln!(text, "{}", lang.turned_off(outcome.turned_off));
    }
    let verdict = outcome.verdict();
    let code = match verdict {
        Verdict::Clean => "1",
        Verdict::Warnings | Verdict::Incomplete => "1;33",
        Verdict::Blocking => "1;31",
    };
    let summary = lang.result(outcome);
    let _ = writeln!(text, "\n{}\n{}", paint(code, &summary), lang.no_guarantee());
    text
}

fn cut(text: &mut String, total: usize, lang: Lang) {
    if total > LISTED {
        let _ = writeln!(text, "  {}", lang.and_more(total - LISTED));
    }
}

type Kind<'a> = (&'a str, &'a str, Severity, bool);

fn kind(notice: &Notice) -> Kind<'_> {
    let Finding { rule, fix, severity, .. } = &notice.finding;
    (rule, fix, *severity, notice.blocks())
}

fn spot(notice: &Notice) -> String {
    let sign = if notice.finding.location.side == Side::Before { "-" } else { "" };
    match notice.place {
        Some(Place { start: (line, column), .. }) => format!("{sign}{line}:{column}"),
        None => sign.to_string(),
    }
}

fn place(notice: &Notice) -> String {
    let location = &notice.finding.location;
    let sign = if location.side == Side::Before { "-" } else { "" };
    match notice.place {
        Some(place) => {
            let (line, column) = place.start;
            format!("{sign}{}:{line}:{column}", location.path.shown())
        }
        None => format!("{sign}{}", location.path.shown()),
    }
}
