//! Picks the useful bits out of an entry: totals, dates, emails, numbers. Used by the D key.
use regex_lite::Regex;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub label: String,
    pub value: String,
}

struct Rules {
    labelled_money: Regex,
    money: Regex,
    refno: Regex,
    email: Regex,
    url: Regex,
    phone: Regex,
    dates: Vec<Regex>,
    time: Regex,
    code: Regex,
    pair: Regex,
    hexcolor: Regex,
    ip: Regex,
}

const MON: &str = "(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec|january|february|march|april|june|july|august|september|october|november|december)";
const CUR: &str = r"(?:US\$|A\$|C\$|[$€£¥₹৳]|(?:USD|EUR|GBP|BDT|INR|JPY|AUD|CAD|Tk\.?|Rs\.?)\s?)";
const CUR_AFTER: &str = r"(?:\s?(?:USD|EUR|GBP|BDT|INR|JPY|AUD|CAD|Tk|taka|টাকা|৳|€))";
const NUM: &str = r"[0-9০-৯](?:[0-9০-৯,]*[0-9০-৯])?(?:\.[0-9০-৯]{1,2})?";

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| {
        let re = |s: &str| Regex::new(s).expect("field rule");
        Rules {
            labelled_money: re(&format!(
                r"(?im)\b((?:grand |sub[- ]?|invoice |order |net )?total(?: (?:due|amount|paid|price))?|amount(?: (?:due|paid|payable))?|balance(?: due)?|vat|tax|discount|shipping|delivery(?: (?:fee|charge))?|price|subtotal|due)\b[ \t]*(?:\([^)\n]*\))?[ \t]*[:=\-]?[ \t]*((?:{CUR})?\s?{NUM}(?:{CUR_AFTER})?)"
            )),
            money: re(&format!(r"(?i)(?:{CUR}\s?{NUM}|{NUM}{CUR_AFTER})")),
            refno: re(r"(?im)\b((?:invoice|order|receipt|bill|booking|reference|ref|ticket|tracking|account|customer|transaction|trx|txn|po|case|policy|serial)(?:[ \t]*(?:no\.?|number|num|id|code|#))?)[ \t]*[:#\-]?[ \t]*#?[ \t]*([A-Z0-9][A-Z0-9\-/_]{2,})\b"),
            email: re(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)+"),
            url: re(r#"(?i)\b(?:https?://|www\.)[^\s<>"'`]+"#),
            phone: re(r"(?:\+[0-9]{1,3}[\s\-.]?|\b0)?\(?[0-9]{2,5}\)?[\s\-.]?[0-9]{3,4}[\s\-.]?[0-9]{3,6}\b"),
            dates: vec![
                re(r"\b[0-9]{4}[-/.][01]?[0-9][-/.][0-3]?[0-9]\b"),
                re(&format!(r"(?i)\b[0-3]?[0-9](?:st|nd|rd|th)?[ \-]{MON}\.?,?[ \-][0-9]{{2,4}}\b")),
                re(&format!(r"(?i)\b{MON}\.? [0-3]?[0-9](?:st|nd|rd|th)?(?:,? [0-9]{{4}})?\b")),
                re(r"\b[0-3]?[0-9][/.\-][01]?[0-9][/.\-][0-9]{2,4}\b"),
                re(r"\b[01]?[0-9]/[0-3]?[0-9]/[0-9]{2,4}\b"),
            ],
            time: re(r"(?i)\b(?:[01]?[0-9]|2[0-3]):[0-5][0-9](?::[0-5][0-9])?(?:\s?[ap]\.?m\b\.?)?"),
            code: re(r"(?i)\b(?:code|otp|pin|passcode)\b[^0-9\n]{0,24}\b([0-9]{4,8})\b"),
            pair: re(r"(?m)^[ \t]*([A-Za-z\u{0980}-\u{09FF}][^\n:=]{1,32}?)[ \t]*[:：][ \t]+(\S[^\n]{0,160})$"),
            hexcolor: re(r"#(?:[0-9A-Fa-f]{8}|[0-9A-Fa-f]{6})\b"),
            ip: re(r"\b(?:[0-9]{1,3}\.){3}[0-9]{1,3}\b"),
        }
    })
}

pub const MAX_FIELDS: usize = 24;

pub fn extract(text: &str) -> Vec<Field> {
    let text = crate::model::clip(text, 20_000);
    let r = rules();
    let mut out: Vec<Field> = vec![];
    let mut add = |label: &str, value: &str| {
        let v = value.trim().trim_end_matches(['.', ',', ';', ')', ']', '>']).trim();
        if v.is_empty() || v == text.trim() || out.len() >= MAX_FIELDS {
            return;
        }
        if out.iter().any(|f| f.value == v) {
            return;
        }
        out.push(Field { label: cap(label), value: v.to_string() });
    };

    // Totals first: the grand total outranks subtotal, tax and the rest.
    let mut money: Vec<(u8, String, String)> = r
        .labelled_money
        .captures_iter(text)
        .map(|c| {
            let l = c[1].to_lowercase();
            let rank = if l.starts_with("grand") {
                0
            } else if l.contains("total") && !l.starts_with("sub") {
                1
            } else if l.contains("due") || l.starts_with("amount") {
                2
            } else {
                3
            };
            (rank, c[1].to_string(), c[2].to_string())
        })
        .collect();
    money.sort_by_key(|m| m.0);
    for (_, l, v) in &money {
        add(l, v);
    }
    for c in r.code.captures_iter(text) {
        add("Code", &c[1]);
    }
    for c in r.refno.captures_iter(text) {
        // "Order placed" is not an order number; a real one has a digit in it.
        if c[2].chars().any(|c| c.is_ascii_digit()) {
            add(&c[1], &c[2]);
        }
    }
    let mut dates: Vec<(usize, usize)> = vec![];
    for re in &r.dates {
        for m in re.find_iter(text) {
            if !dates.iter().any(|(a, b)| m.start() < *b && *a < m.end()) && plausible_date(m.as_str()) {
                dates.push((m.start(), m.end()));
            }
        }
    }
    dates.sort();
    for (a, b) in &dates {
        add("Date", &text[*a..*b]);
    }
    for m in r.email.find_iter(text) {
        add("Email", m.as_str());
    }
    for m in r.url.find_iter(text) {
        add("Link", m.as_str());
    }
    for m in r.phone.find_iter(text) {
        let s = m.as_str().trim();
        let digits = s.chars().filter(|c| c.is_ascii_digit()).count();
        let in_date = dates.iter().any(|(a, b)| m.start() < *b && *a < m.end());
        // A bare run of digits is a phone number only when it starts like one.
        let shaped = s.starts_with(['+', '0', '(']) || s.contains([' ', '-', '.']);
        let glued = text[..m.start()].chars().next_back().is_some_and(|c| c.is_alphanumeric() || "-/#.$€£৳".contains(c));
        if (8..=15).contains(&digits) && shaped && !in_date && !glued && !r.ip.is_match(s) {
            add("Phone", s);
        }
    }
    for m in r.time.find_iter(text) {
        add("Time", m.as_str());
    }
    for c in r.pair.captures_iter(text) {
        let l = c[1].trim();
        if !l.contains("//") && l.split_whitespace().count() <= 5 && !c[2].starts_with("//") {
            add(l, &c[2]);
        }
    }
    for m in r.money.find_iter(text) {
        add("Amount", m.as_str());
    }
    for m in r.hexcolor.find_iter(text) {
        add("Color", m.as_str());
    }
    for m in r.ip.find_iter(text) {
        if m.as_str().split('.').all(|p| p.parse::<u16>().is_ok_and(|n| n < 256)) {
            add("IP address", m.as_str());
        }
    }
    out
}

fn plausible_date(s: &str) -> bool {
    let nums: Vec<u32> = s.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect();
    if s.chars().any(|c| c.is_ascii_alphabetic()) {
        return nums.first().is_some_and(|d| (1..=31).contains(d) || *d > 1000);
    }
    match nums[..] {
        [y, m, d] if y > 1000 => (1..=12).contains(&m) && (1..=31).contains(&d),
        [a, b, _] => (1..=31).contains(&a) && (1..=31).contains(&b) && (a <= 12 || b <= 12),
        _ => false,
    }
}

fn cap(s: &str) -> String {
    let s = s.trim().trim_end_matches([':', '#']).trim();
    let low = if s.len() > 3 && s == s.to_uppercase() { s.to_lowercase() } else { s.to_string() };
    let mut c = low.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
