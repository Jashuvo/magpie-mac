use magpie_core::classify::classify;
use magpie_core::color::Rgba;
use magpie_core::fields::extract;
use magpie_core::model::*;
use magpie_core::transforms::*;

fn item(k: Kind) -> Item {
    Item::blank(k, 0)
}

fn field(t: &str, label: &str) -> Option<String> {
    extract(t).into_iter().find(|f| f.label.eq_ignore_ascii_case(label)).map(|f| f.value)
}

#[test]
fn kinds() {
    for (t, k) in [
        ("hello there, how are you today?", Kind::Text),
        ("https://example.com/a?b=1", Kind::Link),
        ("www.prothomalo.com", Kind::Link),
        ("see https://example.com for more", Kind::Text),
        ("me@example.co.uk", Kind::Email),
        ("#1FA6B8", Kind::Color),
        ("#fff", Kind::Color),
        ("rgb(1, 2, 3)", Kind::Color),
        ("hsl(200, 50%, 40%)", Kind::Color),
        ("#general", Kind::Text),
        ("{\"a\": 1}", Kind::Code),
        ("fn main() {\n    println!(\"hi\");\n}", Kind::Code),
        ("def f(x):\n    return x + 1", Kind::Code),
        ("import numpy as np", Kind::Code),
        ("git commit -m \"x\"", Kind::Code),
        ("const a = 1;", Kind::Code),
        ("Let me know if you can come.", Kind::Text),
        ("From here on, it gets better.", Kind::Text),
        ("Class starts at 9.", Kind::Text),
        ("If (and only if) it rains, call me.", Kind::Text),
        ("আজকের খবর: ঢাকায় বৃষ্টি", Kind::Text),
        ("- milk\n- eggs\n- bread", Kind::Text),
        ("12345", Kind::Number),
        ("   ", Kind::Text),
    ] {
        assert_eq!(classify(t), k, "{t:?}");
    }
}

#[test]
fn colors() {
    let c = Rgba::parse("#1FA6B8").unwrap();
    assert_eq!((c.r, c.g, c.b), (31, 166, 184));
    assert_eq!(c.to_rgb(), "rgb(31, 166, 184)");
    assert_eq!(c.to_hsl(), "hsl(187, 71%, 42%)");
    assert_eq!(c.to_flutter(), "Color(0xFF1FA6B8)");
    assert_eq!(Rgba::parse("rgb(31,166,184)").unwrap().to_hex(), "#1FA6B8");
    assert_eq!(Rgba::parse("rgb(100% 0% 0% / 50%)").unwrap().to_hex(), "#FF000080");
    assert_eq!(Rgba::parse("#0f08").unwrap().to_rgb(), "rgba(0, 255, 0, 0.53)");
    for bad in ["#12", "#12345", "rgb(300,0,0)", "rgb(1,2)", "hsl(1,2,3)", "#১২৩", "teal", "()", "#"] {
        assert!(Rgba::parse(bad).is_none(), "{bad}");
    }
    // Every colour survives HEX -> HSL -> back to within a step.
    for r in (0..=255).step_by(15) {
        for g in (0..=255).step_by(17) {
            for b in (0..=255).step_by(51) {
                let c = Rgba { r: r as u8, g: g as u8, b: b as u8, a: 1.0 };
                let (h, s, l) = c.hsl();
                let d = Rgba::from_hsl(h, s, l, 1.0);
                assert!((c.r as i32 - d.r as i32).abs() <= 1 && (c.g as i32 - d.g as i32).abs() <= 1 && (c.b as i32 - d.b as i32).abs() <= 1, "{c:?} {d:?}");
            }
        }
    }
}

#[test]
fn text_changes() {
    let r = |a, t: &str| run_text(a, &[t]);
    assert_eq!(r(Action::Upper, "Straße é"), "STRASSE É");
    assert_eq!(r(Action::TitleCase, "the lord of the rings"), "The Lord of the Rings");
    assert_eq!(r(Action::TitleCase, "A GUIDE TO NASA"), "A Guide to Nasa");
    assert_eq!(r(Action::TitleCase, "what NASA and iPhone share"), "What NASA and iPhone Share");
    assert_eq!(r(Action::TitleCase, "well-known  facts\nof life"), "Well-Known  Facts\nOf Life");
    assert_eq!(r(Action::Sentence, "HELLO THERE. HOW ARE YOU? i'm fine, i think"), "Hello there. How are you? I'm fine, I think");
    assert_eq!(r(Action::Sentence, "version 2.5 is out"), "Version 2.5 is out");
    assert_eq!(r(Action::Tidy, "  a   b \n\n\n  c  \n\n"), "a b\n\nc");
    assert_eq!(r(Action::OneLine, "a\n  b\r\nc"), "a b c");
    assert_eq!(r(Action::Bullets, "- one\n* two\n\nthree"), "• one\n• two\n• three");
    assert_eq!(r(Action::Numbered, "one\ntwo"), "1. one\n2. two");
    assert_eq!(r(Action::SortLines, "b\nA\nc"), "A\nb\nc");
    assert_eq!(r(Action::UniqueLines, "a\nb\na\nb\nc"), "a\nb\nc");
    assert_eq!(r(Action::JsonPretty, "{\"b\":1.10,\"a\":[1,2],\"e\":{},\"s\":\"x, {y}: \\\"z\\\"\"}"), "{\n  \"b\": 1.10,\n  \"a\": [\n    1,\n    2\n  ],\n  \"e\": {},\n  \"s\": \"x, {y}: \\\"z\\\"\"\n}");
    let big = "{\"n\": 12345678901234567890123, \"a\": [ ] }";
    assert_eq!(r(Action::JsonMinify, big), "{\"n\":12345678901234567890123,\"a\":[]}");
    assert_eq!(r(Action::JsonMinify, &r(Action::JsonPretty, big)), r(Action::JsonMinify, big));
    assert_eq!(run_text(Action::MergeLines, &["a\n", "b", "c"]), "a\nb\nc");
    assert_eq!(run_text(Action::MergeCommas, &[" a ", "", "b"]), "a, b");
}

#[test]
fn links() {
    for (a, b) in [
        ("https://x.com/a?utm_source=t&id=5&fbclid=zz#top", "https://x.com/a?id=5#top"),
        ("https://x.com/a?utm_source=t", "https://x.com/a"),
        ("https://youtu.be/abc?si=QQ&t=10", "https://youtu.be/abc?t=10"),
        ("https://shop.com/?si=keep", "https://shop.com/?si=keep"),
        ("https://x.com/a#b?c", "https://x.com/a#b?c"),
        ("https://x.com/plain", "https://x.com/plain"),
    ] {
        assert_eq!(clean_link(a), b);
    }
    assert_eq!(percent_decode("https://x.com/%E0%A6%86%E0%A6%AE%E0%A6%BF%20a"), "https://x.com/আমি a");
    assert_eq!(percent_decode("100%"), "100%");
    assert_eq!(percent_decode("%zz%4"), "%zz%4");
    assert_eq!(percent_decode("%41"), "A");
    assert_eq!(percent_decode("%ff"), "%ff");
    assert_eq!(link_name("https://www.example.com/blog/how-to-fix-it.html?x=1"), "how to fix it (example.com)");
    assert_eq!(link_name("https://example.com"), "example.com");
}

#[test]
fn page_ranges() {
    assert_eq!(parse_pages("1-3, 5", 9), Some(vec![1, 2, 3, 5]));
    assert_eq!(parse_pages("4-", 6), Some(vec![4, 5, 6]));
    assert_eq!(parse_pages("2,2,1", 6), Some(vec![2, 1]));
    for bad in ["", "0", "7", "3-1", "a", "1-9", "-3", ","] {
        assert_eq!(parse_pages(bad, 6), None, "{bad}");
    }
}

#[test]
fn picks_fields_from_an_invoice() {
    let t = "ACME Studio\nInvoice No: INV-2026-0042\nDate: 14 December 2026\nDue 2026-12-31\nSubtotal: $1,100.00\nVAT (10%): $110.00\nTotal due: $1,210.00\n\nQuestions? billing@acme.studio or +880 1712-345678\nhttps://acme.studio/pay/42.";
    let f = extract(t);
    assert_eq!(f[0].label, "Total due");
    assert_eq!(f[0].value, "$1,210.00");
    assert_eq!(field(t, "Invoice no.").or(field(t, "Invoice no")).as_deref(), Some("INV-2026-0042"));
    assert_eq!(field(t, "Subtotal").as_deref(), Some("$1,100.00"));
    assert_eq!(field(t, "Vat").as_deref(), Some("$110.00"));
    assert_eq!(field(t, "Email").as_deref(), Some("billing@acme.studio"));
    assert_eq!(field(t, "Phone").as_deref(), Some("+880 1712-345678"));
    assert_eq!(field(t, "Link").as_deref(), Some("https://acme.studio/pay/42"));
    let dates: Vec<_> = f.iter().filter(|f| f.label == "Date").map(|f| f.value.as_str()).collect();
    assert_eq!(dates, ["14 December 2026", "2026-12-31"]);
}

#[test]
fn picks_other_fields() {
    assert_eq!(field("Your bKash OTP is 482913. Do not share.", "Code").as_deref(), Some("482913"));
    assert_eq!(field("মোট ৳ ১,২৫০ টাকা", "Amount").as_deref(), Some("৳ ১,২৫০"));
    assert_eq!(field("Total: Tk 1,250", "Total").as_deref(), Some("Tk 1,250"));
    assert_eq!(field("Meet at 3:30 PM on Jan 5", "Time").as_deref(), Some("3:30 PM"));
    assert_eq!(field("Meet at 3:30 PM on Jan 5", "Date").as_deref(), Some("Jan 5"));
    assert_eq!(field("Name: Rahim Uddin\nCity: Dhaka", "City").as_deref(), Some("Dhaka"));
    assert_eq!(field("call 01712345678 now", "Phone").as_deref(), Some("01712345678"));
    assert_eq!(field("server 192.168.0.12 is up", "IP address").as_deref(), Some("192.168.0.12"));
    assert_eq!(field("server 192.168.0.12 is up", "Phone"), None);
    assert_eq!(field("ship 1234567890 units", "Phone"), None);
    assert_eq!(field("Order placed today", "Order"), None);
    assert_eq!(field("version 45/99/2020", "Date"), None);
    assert!(extract("just a plain sentence").is_empty());
    assert!(extract("").is_empty());
    // One value that is the whole text is not worth offering.
    assert!(extract("me@example.com").is_empty());
}

#[test]
fn fields_never_hang_or_panic_on_odd_text() {
    for t in ["৳৳৳৳", "::::", "total total total", "1-1-1-1-1-1-1-1", &"9".repeat(30_000), &"a@".repeat(9000), &"total: ".repeat(3000), "😀: 😀", "a:\u{0} b"] {
        let start = std::time::Instant::now();
        extract(t);
        assert!(start.elapsed().as_millis() < 1500, "slow on {:?}: {:?}", t.chars().take(12).collect::<String>(), start.elapsed());
    }
}

#[test]
fn small_helpers() {
    assert_eq!(clip("আমি", 4), "আ");
    assert_eq!(title_of("\n\n  a   b\n c"), "a b  c");
    assert_eq!(file_name("/a/b c.png"), "b c.png");
    assert_eq!(file_name("/a/dir/"), "dir");
    assert!(has_ext("/a/B.PNG", IMAGE_EXT));
    assert!(!has_ext("/a/.png", IMAGE_EXT));
    assert_eq!(human_bytes(999), "999 bytes");
    assert_eq!(human_bytes(1_500_000), "1.5 MB");
    assert_eq!(ago(100_000_000, 100_000_000 - 7_200_000), "2 hr ago");
}

#[test]
fn sorting_hard_cases() {
    use Kind::*;
    let cases: &[(&str, Kind)] = &[
        // Bangla
        ("ঢাকায় আজ সন্ধ্যায় বৃষ্টি হতে পারে।", Text),
        ("আজকের খবর: https://www.prothomalo.com/a পড়ুন", Text),
        ("https://www.prothomalo.com/bangladesh/ঢাকায়-বৃষ্টি", Link),
        ("৳ ১,২৫০", Number),
        ("১২৫০ টাকা", Number),
        ("০১৭১২-৩৪৫৬৭৮", Number),
        ("২৯ ডিসেম্বর ২০২৬", Text),
        ("মোট ৫টি আম", Text),
        ("// এটি একটি মন্তব্য\nlet নাম = \"রহিম\";\nprintln!(\"{}\", নাম);", Code),
        ("শিরোনাম: নতুন মেট্রো রুট\n  - উত্তরা\n  - মতিঝিল", Text),
        // Links
        ("https://a.com/x\nhttps://b.org/y\n\nhttps://c.net", Link),
        ("https://a.com/x\nsee this", Text),
        ("prothomalo.com/bangladesh", Link),
        ("www.example.com", Link),
        ("github.com", Link),
        ("main.rs", Text),
        ("notes.txt", Text),
        ("index.js", Text),
        ("com.apple.finder", Text),
        ("1.2.3.4", Number),
        ("v2.0.1", Text),
        ("e.g.", Text),
        ("Node.js", Text),
        // Emails
        ("me@example.com", Email),
        ("mailto:me@example.com", Email),
        ("Write to me@example.com", Text),
        ("@someone", Text),
        // Numbers
        ("+880 1712-345678", Number),
        ("$1,100.00", Number),
        ("42", Number),
        ("12.5%", Number),
        ("2026-12-29", Number),
        ("10:30 AM", Number),
        ("100\n250\n75.5", Number),
        ("#1234", Number),
        ("3 apples", Text),
        ("Room 42", Text),
        ("INV-2026-0042", Text),
        ("...", Text),
        ("--", Text),
        // Colors
        ("#1FA6B8", Color),
        ("#fff", Color),
        ("rgb(1, 2, 3)", Color),
        ("#hashtag", Text),
        // Code
        ("export function f(a) {\n  return a;\n}", Code),
        ("<div class=\"a\">\n  <p>Hello</p>\n</div>", Code),
        ("SELECT * FROM users WHERE id = 1;", Code),
        ("npm install three --save", Code),
        ("git commit -m \"fix\"", Code),
        ("def f(x):\n    return x + 1", Code),
        ("{\"a\": 1, \"b\": [1,2]}", Code),
        (".box {\n  color: red;\n  margin: 0;\n}", Code),
        ("#!/bin/bash\necho hi", Code),
        ("name: build\non: push\njobs:\n  test:\n    runs-on: ubuntu", Text),
        // Prose that looks a little like code
        ("I like this; it works; we keep it.", Text),
        ("Let me know if this works for you.", Text),
        ("import duties will rise next year", Text),
        ("public transport is late today", Text),
        ("From here on, we walk.", Text),
        ("Class starts at nine, bring a pen", Text),
        ("Go to Settings > Privacy > Accessibility", Text),
        ("Dear Sam,\n\n    Thanks for the note.\n\nBest,\nJo", Text),
        ("- milk\n- eggs\n- rice", Text),
        ("Total: $5 (paid)", Text),
        ("a -> b", Text),
    ];
    let wrong: Vec<String> = cases.iter().filter(|(t, k)| classify(t) != *k).map(|(t, k)| format!("{t:?} is {:?}, not {k:?}", classify(t))).collect();
    assert!(wrong.is_empty(), "{} of {} wrong:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn shelves_hold_what_they_say() {
    let f = |files: &[&str]| Item { kind: Kind::Files, files: files.iter().map(|s| s.to_string()).collect(), ..item(Kind::Files) };
    let on = |i: &Item| Shelf::ALL.into_iter().filter(|s| s.has(i)).collect::<Vec<_>>();
    assert_eq!(on(&f(&["/a/x.PNG"])), [Shelf::Images, Shelf::Files]);
    assert_eq!(on(&f(&["/a/x.png", "/a/y.jpg"])), [Shelf::Images, Shelf::Files]);
    assert_eq!(on(&f(&["/a/x.png", "/a/y.zip"])), [Shelf::Files]);
    assert_eq!(on(&f(&["/a/x.pdf"])), [Shelf::Files, Shelf::Pdfs]);
    assert_eq!(on(&f(&["/a/x.mov"])), [Shelf::Files, Shelf::Media]);
    assert_eq!(on(&item(Kind::Image)), [Shelf::Images]);
    assert_eq!(on(&item(Kind::Group)), [Shelf::Groups]);
    // Every kind has a shelf, or an entry could only be found under Everything.
    for k in [Kind::Text, Kind::Code, Kind::Link, Kind::Email, Kind::Color, Kind::Image, Kind::Pdf, Kind::Files, Kind::Group, Kind::Number] {
        assert!(!on(&Item { files: vec!["/a".into()], ..item(k) }).is_empty(), "{k:?}");
    }
    let l = [item(Kind::Text), item(Kind::Text), item(Kind::Link)];
    assert_eq!(Shelf::counts(l.iter()), [(Shelf::Text, 2), (Shelf::Links, 1)]);
}

#[test]
fn colouring_code_changes_no_letter() {
    let src = "// note: \"x\"\nlet s = \"it's\"; /* a\nb */ fn go(n) { return n + 42.5; }\n# py\nurl = 'http://a.b/c' # end\nI can't stop\n<div>ঢাকা</div>";
    let out = magpie_core::highlight::lines(src, 99, 999);
    let back: Vec<String> = out.iter().map(|l| l.iter().map(|p| p.1.as_str()).collect()).collect();
    assert_eq!(back.join("\n"), src);
    use magpie_core::highlight::Tok;
    let find = |s: &str| out.iter().flatten().find(|p| p.1.contains(s)).unwrap().0;
    assert_eq!((find("note"), find("it's"), find("42.5"), find("return"), find("b */"), find("http:")), (Tok::Note, Tok::Str, Tok::Num, Tok::Word, Tok::Note, Tok::Str));
}

#[test]
fn digits_both_ways() {
    use magpie_core::transforms::{digits, run_text, Action};
    assert_eq!(digits("৳ ১,২৫০", '০', '0'), "৳ 1,250");
    assert_eq!(run_text(Action::DigitsBangla, &["+880 17"]), "+৮৮০ ১৭");
    assert_eq!(run_text(Action::MarkdownLink, &["https://a.b/c\nThe [real] name"]), "[The real name](https://a.b/c)");
}

#[test]
fn only_plain_public_links_are_asked_for_a_name() {
    use magpie_core::links::may_ask;
    for u in [
        "https://www.prothomalo.com/bangladesh/capital/metro-rail-new-route",
        "https://en.wikipedia.org/wiki/Magpie#Diet",
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "http://bbc.com/bengali",
        "https://news.ycombinator.com/item?id=41234567",
        "https://bn.wikipedia.org/wiki/%E0%A6%A2%E0%A6%BE%E0%A6%95%E0%A6%BE",
        "https://example.org/monkey-keyboard-codes",
    ] {
        assert!(may_ask(u).is_some(), "{u}");
    }
    assert_eq!(may_ask("https://en.wikipedia.org/wiki/Magpie#Diet").as_deref(), Some("https://en.wikipedia.org/wiki/Magpie"));
    for u in [
        "ftp://files.org/a", "mailto:a@b.co", "file:///etc/hosts", "https://localhost/a", "http://192.168.0.1/admin", "http://10.0.0.8", "http://printer.local/", "http://intranet/wiki", "https://box.lan/",
        "https://me:pw@site.com/", "https://site.com:8443/x", "http://[::1]/", "https://site.com/reset/abc", "https://site.com/login?next=/", "https://site.com/a?token=1", "https://site.com/x?access_token=q",
        "https://mail.site.com/unsubscribe?u=1", "https://site.com/invite/3fj", "https://zoom.us/j/9?pwd=abc", "https://docs.google.com/document/d/1A2b3C4d5E6f7G8h9I0jKLMNOPQRSTUV/edit", "https://site.com/verify-email/1",
        "https://site.com/a b", "https://site.com/\"x", "https://1.2.3.4/", "https://2130706433/", "https://x.home.arpa/", "https://%6c.com/",
    ] {
        assert!(may_ask(u).is_none(), "{u}");
    }
}

#[test]
fn page_names_are_read_from_the_page() {
    use magpie_core::links::title_in;
    let t = |s: &str| title_in(s.as_bytes());
    assert_eq!(t("<html><head><TITLE lang=en>\n Tom &amp; Jerry&#39;s \n day </TITLE>").as_deref(), Some("Tom & Jerry's day"));
    assert_eq!(t("<title>আজকের খবর &ndash; সাফ</title>").as_deref(), Some("আজকের খবর – সাফ"));
    assert_eq!(t("<meta property='og:title' content='Hello &quot;you&quot;'>").as_deref(), Some("Hello \"you\""));
    assert_eq!(t("<title></title><meta content=\"From meta\" property=\"og:title\">").as_deref(), Some("From meta"));
    assert_eq!(t("<title>a &unknown; b &").as_deref(), None);
    assert_eq!(t("<title>a &unknown; b & c</title>").as_deref(), Some("a &unknown; b & c"));
    assert_eq!(t("<title>Just a moment...</title>"), None);
    assert_eq!(t("no name here"), None);
    assert_eq!(t("<meta"), None);
    assert_eq!(t("<title"), None);
    assert_eq!(title_in(&[0xff; 60]), None);
    assert_eq!(t(&format!("<title>{}</title>", "x".repeat(900))).unwrap().len(), 160);
    // İ grows when lowercased the full way; positions must still line up.
    assert_eq!(t("İİİ<title>İstanbul</title>").as_deref(), Some("İstanbul"));
}
