//! Small helpers around Apple's own controls: text styles, colours, symbols, layout, tables, and the
//! see-through back that floating panels stand on. Nothing here draws a control of its own.
use crate::app::store;
use crate::media;
use crate::util::{guard, log};
use magpie_core::color::Rgba;
use magpie_core::highlight::Tok;
use magpie_core::ui::list::Icon;
use magpie_core::ui::page::{Ink, Para, Style};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, AllocAnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::kCACornerCurveContinuous;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;

pub fn s(t: &str) -> Retained<NSString> {
    NSString::from_str(t)
}

pub fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("main thread")
}

pub fn size(w: f64, h: f64) -> NSSize {
    NSSize::new(w, h)
}
pub fn area(w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(0.0, 0.0), size(w, h))
}

/// Whether this macOS has a class. Newer ones are only used after asking here.
pub fn has_class(name: &std::ffi::CStr) -> bool {
    AnyClass::get(name).is_some()
}

/// Whether an object answers to a message. Same reason.
pub fn can(o: &AnyObject, what: Sel) -> bool {
    unsafe { msg_send![o, respondsToSelector: what] }
}

// ---- text ---------------------------------------------------------------------------------------------------

thread_local! {
    static FONTS: RefCell<HashMap<Style, Retained<NSFont>>> = RefCell::default();
    static INKS: RefCell<HashMap<Ink, Retained<NSColor>>> = RefCell::default();
    static ICONS: RefCell<HashMap<String, Retained<NSImage>>> = RefCell::default();
    static MISSING: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

/// The system's own text styles, so sizes follow macOS.
pub fn font(st: Style) -> Retained<NSFont> {
    if let Some(f) = FONTS.with(|c| c.borrow().get(&st).cloned()) {
        return f;
    }
    let of = |t: &NSFontTextStyle| unsafe { NSFont::preferredFontForTextStyle_options(t, &NSDictionary::new()) };
    let f = unsafe {
        match st {
            Style::LargeTitle => of(NSFontTextStyleLargeTitle),
            Style::Title => of(NSFontTextStyleTitle2),
            Style::Title3 => of(NSFontTextStyleTitle3),
            Style::Headline => of(NSFontTextStyleHeadline),
            Style::Body => of(NSFontTextStyleBody),
            Style::Callout => of(NSFontTextStyleCallout),
            Style::Small => of(NSFontTextStyleSubheadline),
            Style::Mono => NSFont::monospacedSystemFontOfSize_weight(NSFont::systemFontSize() - 1.0, NSFontWeightRegular),
        }
    };
    FONTS.with(|c| c.borrow_mut().insert(st, f.clone()));
    f
}

/// A colour with one shade for light and one for dark.
fn both(light: (u8, u8, u8), dark: (u8, u8, u8)) -> Retained<NSColor> {
    let c = |(r, g, b)| (r, g, b, 1.0);
    shades(c(light), c(dark))
}

/// The same, each as see-through as it says.
fn shades(light: (u8, u8, u8, f64), dark: (u8, u8, u8, f64)) -> Retained<NSColor> {
    let c = |(r, g, b, a): (u8, u8, u8, f64)| NSColor::colorWithSRGBRed_green_blue_alpha(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, a);
    let (l, d) = (c(light), c(dark));
    let pick = block2::RcBlock::new(move |a: NonNull<NSAppearance>| -> NonNull<NSColor> {
        let a = unsafe { a.as_ref() };
        let dark = unsafe { a.bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua])) }.is_some_and(|n| unsafe { &*n == NSAppearanceNameDarkAqua });
        NonNull::from(if dark { &*d } else { &*l })
    });
    unsafe { NSColor::colorWithName_dynamicProvider(None, &pick) }
}

pub fn ink(i: Ink) -> Retained<NSColor> {
    if let Some(c) = INKS.with(|m| m.borrow().get(&i).cloned()) {
        return c;
    }
    let c = match i {
        Ink::First | Ink::Code(Tok::Plain) => NSColor::labelColor(),
        // A little stronger than macOS's own greys, which are hard to read on glass.
        Ink::Second | Ink::Code(Tok::Note) => shades((0, 0, 0, 0.64), (255, 255, 255, 0.70)),
        Ink::Third => shades((0, 0, 0, 0.44), (255, 255, 255, 0.46)),
        Ink::Link => NSColor::linkColor(),
        Ink::Bad => NSColor::systemRedColor(),
        Ink::Code(Tok::Word) => both((155, 35, 147), (252, 95, 163)),
        Ink::Code(Tok::Str) => both((196, 26, 22), (252, 106, 93)),
        Ink::Code(Tok::Num) => both((28, 0, 207), (208, 191, 105)),
        Ink::Code(Tok::Name) => both((50, 109, 116), (103, 183, 164)),
    };
    INKS.with(|m| m.borrow_mut().insert(i, c.clone()));
    c
}

type Attrs = Retained<NSDictionary<NSString, AnyObject>>;

pub fn attrs(f: &NSFont, c: &NSColor, p: Option<&NSParagraphStyle>) -> Attrs {
    let (f, c): (&AnyObject, &AnyObject) = (f, c);
    unsafe {
        match p {
            Some(p) => {
                let p: &AnyObject = p;
                NSDictionary::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName], &[f, c, p])
            }
            None => NSDictionary::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName], &[f, c]),
        }
    }
}

pub fn piece(t: &str, a: &Attrs) -> Retained<NSAttributedString> {
    unsafe { NSAttributedString::new_with_attributes(&s(t), a) }
}

/// Paragraphs as one styled text.
pub fn styled(paras: &[Para], center: bool) -> Retained<NSAttributedString> {
    let all = NSMutableAttributedString::new();
    for (i, p) in paras.iter().enumerate() {
        let ps = NSMutableParagraphStyle::new();
        ps.setParagraphSpacing(p.after);
        ps.setAlignment(if center { NSTextAlignment::Center } else { NSTextAlignment::Natural });
        ps.setLineBreakMode(if p.cut { NSLineBreakMode::ByTruncatingTail } else { NSLineBreakMode::ByWordWrapping });
        for r in &p.runs {
            all.appendAttributedString(&piece(&r.s, &attrs(&font(r.style), &ink(r.ink), Some(&ps))));
        }
        if i + 1 < paras.len() {
            let (st, k) = p.runs.last().map_or((Style::Body, Ink::First), |r| (r.style, r.ink));
            all.appendAttributedString(&piece("\n", &attrs(&font(st), &ink(k), Some(&ps))));
        }
    }
    Retained::into_super(all)
}

/// One line of text that ends in … when there is no room.
pub fn label(t: &str, st: Style, k: Ink) -> Retained<NSTextField> {
    let l = NSTextField::labelWithString(&s(t), mtm());
    l.setFont(Some(&font(st)));
    l.setTextColor(Some(&ink(k)));
    l.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    l.setTranslatesAutoresizingMaskIntoConstraints(false);
    l.setContentCompressionResistancePriority_forOrientation(240.0, NSLayoutConstraintOrientation::Horizontal);
    l
}

/// Text that goes on to as many lines as it needs, `wide` points across.
pub fn prose(t: &str, st: Style, k: Ink, wide: f64) -> Retained<NSTextField> {
    let l = NSTextField::wrappingLabelWithString(&s(t), mtm());
    l.setFont(Some(&font(st)));
    l.setTextColor(Some(&ink(k)));
    l.setSelectable(false);
    l.setPreferredMaxLayoutWidth(wide);
    l.setTranslatesAutoresizingMaskIntoConstraints(false);
    l
}

pub fn set_text(l: &NSTextField, t: &str) {
    if l.stringValue().to_string() != t {
        l.setStringValue(&s(t));
    }
}

// ---- symbols and small pictures --------------------------------------------------------------------------------

/// One of Apple's symbols. A name this Mac does not know gives a plain square and a line in the report.
pub fn symbol(name: &str, say: &str) -> Retained<NSImage> {
    let words = (!say.is_empty()).then(|| s(say));
    if let Some(i) = NSImage::imageWithSystemSymbolName_accessibilityDescription(&s(name), words.as_deref()) {
        return i;
    }
    MISSING.with(|m| {
        let mut m = m.borrow_mut();
        if !m.iter().any(|x| x == name) {
            m.push(name.into());
            log(&format!("this Mac has no symbol called {name}"));
        }
    });
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&s("square"), words.as_deref()).unwrap_or_else(|| NSImage::initWithSize(NSImage::alloc(), size(16.0, 16.0)))
}

pub fn symbol_at(name: &str, points: f64) -> Retained<NSImage> {
    let i = symbol(name, "");
    i.imageWithSymbolConfiguration(&NSImageSymbolConfiguration::configurationWithPointSize_weight(points, unsafe { NSFontWeightRegular })).unwrap_or(i)
}

/// Symbols this Mac turned out not to have.
pub fn missing() -> Vec<String> {
    for n in magpie_core::ui::sym::ALL {
        let _ = symbol(n, "");
    }
    MISSING.with(|m| m.borrow().clone())
}

pub fn image_view(i: Option<&NSImage>) -> Retained<NSImageView> {
    let v = NSImageView::initWithFrame(NSImageView::alloc(mtm()), area(16.0, 16.0));
    v.setImage(i);
    v.setEditable(false);
    v.setImageScaling(NSImageScaling::ScaleProportionallyDown);
    v.setTranslatesAutoresizingMaskIntoConstraints(false);
    v
}

pub fn colour(c: Rgba) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0, c.a as f64)
}

/// A picture that macOS asks for again whenever it is shown at another size or on another screen.
fn made(w: f64, h: f64, f: impl Fn(NSRect) + 'static) -> Retained<NSImage> {
    let b = block2::RcBlock::new(move |r: NSRect| -> Bool {
        guard("a small picture", || f(r));
        Bool::YES
    });
    NSImage::imageWithSize_flipped_drawingHandler(size(w, h), false, &b)
}

/// Keeps a picture in memory at the one small size it is used at. App icons come in sizes up to very large.
fn shrunk(whole: &NSImage, side: f64) -> Retained<NSImage> {
    let px = (side * 2.0) as u32;
    let small = NSImage::initWithSize(NSImage::alloc(), size(side, side));
    let whole = whole.retain();
    match media::drawn(px, px, &|r| whole.drawInRect(r)) {
        Some(rep) => {
            small.addRepresentation(&rep);
            small
        }
        None => whole,
    }
}

fn kept(key: String, make: impl FnOnce() -> Option<Retained<NSImage>>) -> Option<Retained<NSImage>> {
    if let Some(i) = ICONS.with(|c| c.borrow().get(&key).cloned()) {
        return Some(i);
    }
    let i = make()?;
    ICONS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 160 {
            c.clear();
        }
        c.insert(key, i.clone());
    });
    Some(i)
}

/// What stands at the start of a row. True when it is a symbol, which takes the colour of the text.
pub fn icon(i: &Icon, side: f64) -> (Retained<NSImage>, bool) {
    let round = side * 0.19;
    let other = match i {
        Icon::Symbol(n) => return (kept(format!("s{n}{side}"), || Some(symbol_at(n, side * 0.53))).unwrap_or_else(|| symbol(n, "")), true),
        Icon::Swatch(c) => Some(swatch(*c, side, side, round)),
        Icon::Thumb(b) => kept(format!("b{side}{b}"), || {
            let whole = store().and_then(|s| s.get(*b).ok()).and_then(|d| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&d)))?;
            // Drawn once, at the size it is shown at, so the stored one need not stay in memory.
            let square = made(side, side, move |r| {
                let z = whole.size();
                if z.width <= 0.0 || z.height <= 0.0 {
                    return;
                }
                NSGraphicsContext::saveGraphicsState_class();
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, round, round).addClip();
                // Fills the square, and cuts off what sticks out.
                let k = (r.size.width / z.width).max(r.size.height / z.height);
                let (w, h) = (z.width * k, z.height * k);
                let to = NSRect::new(NSPoint::new(r.origin.x + (r.size.width - w) / 2.0, r.origin.y + (r.size.height - h) / 2.0), size(w, h));
                whole.drawInRect_fromRect_operation_fraction(to, NSRect::ZERO, NSCompositingOperation::SourceOver, 1.0);
                NSGraphicsContext::restoreGraphicsState_class();
            });
            Some(shrunk(&square, side))
        }),
        Icon::File(f) => file_icon(f, side),
    };
    match other {
        Some(i) => (i, false),
        None => (symbol_at("doc", side * 0.53), true),
    }
}

pub fn swatch(c: Rgba, w: f64, h: f64, round: f64) -> Retained<NSImage> {
    let fill = colour(c);
    made(w, h, move |r| {
        let p = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(NSRect::new(NSPoint::new(r.origin.x + 0.5, r.origin.y + 0.5), size(r.size.width - 1.0, r.size.height - 1.0)), round, round);
        fill.setFill();
        p.fill();
        NSColor::separatorColor().setStroke();
        p.stroke();
    })
}

pub fn file_icon(path: &str, side: f64) -> Option<Retained<NSImage>> {
    kept(format!("f{side}{path}"), || Some(shrunk(&NSWorkspace::sharedWorkspace().iconForFile(&s(path)), side)))
}

pub fn app_icon(id: &str, side: f64) -> Option<Retained<NSImage>> {
    if id.is_empty() {
        return None;
    }
    kept(format!("a{side}{id}"), || {
        let p = NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&s(id))?.path()?;
        Some(shrunk(&NSWorkspace::sharedWorkspace().iconForFile(&p), side))
    })
}

/// Forgets small pictures, since the numbers they are kept under mean something else in the made-up history.
pub fn forget_icons() {
    ICONS.with(|c| c.borrow_mut().clear());
}

// ---- layout -----------------------------------------------------------------------------------------------------

pub fn plain(m: MainThreadMarker) -> Retained<NSView> {
    let v = NSView::initWithFrame(NSView::alloc(m), area(10.0, 10.0));
    v.setTranslatesAutoresizingMaskIntoConstraints(false);
    v
}

fn put(parent: &NSView, child: &NSView) {
    child.setTranslatesAutoresizingMaskIntoConstraints(false);
    if unsafe { child.superview() }.is_none_or(|p| !std::ptr::eq(&*p, parent)) {
        parent.addSubview(child);
    }
}

/// Places `child` inside `parent`, this far from its top, left, bottom and right.
pub fn pin(child: &NSView, parent: &NSView, t: f64, l: f64, b: f64, r: f64) {
    put(parent, child);
    child.topAnchor().constraintEqualToAnchor_constant(&parent.topAnchor(), t).setActive(true);
    child.leadingAnchor().constraintEqualToAnchor_constant(&parent.leadingAnchor(), l).setActive(true);
    child.bottomAnchor().constraintEqualToAnchor_constant(&parent.bottomAnchor(), -b).setActive(true);
    child.trailingAnchor().constraintEqualToAnchor_constant(&parent.trailingAnchor(), -r).setActive(true);
}

pub fn left(child: &NSView, parent: &NSView, by: f64) {
    put(parent, child);
    child.leadingAnchor().constraintEqualToAnchor_constant(&parent.leadingAnchor(), by).setActive(true);
}
pub fn right(child: &NSView, parent: &NSView, by: f64) {
    put(parent, child);
    child.trailingAnchor().constraintEqualToAnchor_constant(&parent.trailingAnchor(), -by).setActive(true);
}
pub fn top(child: &NSView, parent: &NSView, by: f64) {
    put(parent, child);
    child.topAnchor().constraintEqualToAnchor_constant(&parent.topAnchor(), by).setActive(true);
}
pub fn bottom(child: &NSView, parent: &NSView, by: f64) {
    put(parent, child);
    child.bottomAnchor().constraintEqualToAnchor_constant(&parent.bottomAnchor(), -by).setActive(true);
}
pub fn middle(child: &NSView, parent: &NSView) {
    put(parent, child);
    child.centerYAnchor().constraintEqualToAnchor(&parent.centerYAnchor()).setActive(true);
}
pub fn center(child: &NSView, parent: &NSView) {
    put(parent, child);
    child.centerXAnchor().constraintEqualToAnchor(&parent.centerXAnchor()).setActive(true);
}
/// `b` starts this far below `a`.
pub fn under(b: &NSView, a: &NSView, by: f64) {
    b.topAnchor().constraintEqualToAnchor_constant(&a.bottomAnchor(), by).setActive(true);
}
/// `b` starts this far to the right of `a`.
pub fn after(b: &NSView, a: &NSView, by: f64) {
    b.leadingAnchor().constraintEqualToAnchor_constant(&a.trailingAnchor(), by).setActive(true);
}
/// `b` starts at least this far to the right of `a`.
pub fn clear_of(b: &NSView, a: &NSView, by: f64) {
    b.leadingAnchor().constraintGreaterThanOrEqualToAnchor_constant(&a.trailingAnchor(), by).setActive(true);
}
pub fn wide(v: &NSView, w: f64) -> Retained<NSLayoutConstraint> {
    v.setTranslatesAutoresizingMaskIntoConstraints(false);
    let c = v.widthAnchor().constraintEqualToConstant(w);
    c.setActive(true);
    c
}
pub fn tall(v: &NSView, h: f64) -> Retained<NSLayoutConstraint> {
    v.setTranslatesAutoresizingMaskIntoConstraints(false);
    let c = v.heightAnchor().constraintEqualToConstant(h);
    c.setActive(true);
    c
}

/// No wider than what is in it, and nothing at all when that is hidden.
pub fn tight(v: &NSView) {
    let c = v.widthAnchor().constraintEqualToConstant(0.0);
    c.setPriority(800.0);
    c.setActive(true);
}

pub fn stack(vertical: bool, gap: f64, views: &[&NSView]) -> Retained<NSStackView> {
    for v in views {
        v.setTranslatesAutoresizingMaskIntoConstraints(false);
    }
    let st = NSStackView::stackViewWithViews(&NSArray::from_slice(views), mtm());
    st.setOrientation(if vertical { NSUserInterfaceLayoutOrientation::Vertical } else { NSUserInterfaceLayoutOrientation::Horizontal });
    st.setAlignment(if vertical { NSLayoutAttribute::Leading } else { NSLayoutAttribute::CenterY });
    st.setSpacing(gap);
    st.setTranslatesAutoresizingMaskIntoConstraints(false);
    st
}

/// A thin line across, or down.
pub fn rule(vertical: bool) -> Retained<NSBox> {
    let b = NSBox::initWithFrame(NSBox::alloc(mtm()), if vertical { area(1.0, 50.0) } else { area(50.0, 1.0) });
    b.setBoxType(NSBoxType::Separator);
    b.setTranslatesAutoresizingMaskIntoConstraints(false);
    if vertical {
        wide(&b, 1.0);
    } else {
        tall(&b, 1.0);
    }
    b
}

/// One of the system's soft fills with round corners, the way settings are grouped, behind whatever is put in
/// the view. The box only paints: it has no say in the size.
pub fn filled(radius: f64) -> (Retained<NSView>, Retained<NSBox>) {
    let v = plain(mtm());
    let b = NSBox::initWithFrame(NSBox::alloc(mtm()), area(100.0, 30.0));
    b.setBoxType(NSBoxType::Custom);
    b.setTitlePosition(NSTitlePosition::NoTitle);
    b.setBorderWidth(0.0);
    b.setCornerRadius(radius);
    b.setFillColor(&NSColor::quaternarySystemFillColor());
    pin(&b, &v, 0.0, 0.0, 0.0, 0.0);
    (v, b)
}

/// A scrolling text that can be long. With `picks`, its words can be selected and copied.
pub fn reader(picks: bool, inset: f64) -> (Retained<NSScrollView>, Retained<NSTextView>) {
    let m = mtm();
    let sc = NSScrollView::initWithFrame(NSScrollView::alloc(m), area(300.0, 300.0));
    sc.setDrawsBackground(false);
    sc.setBorderType(NSBorderType::NoBorder);
    sc.setHasVerticalScroller(true);
    sc.setAutohidesScrollers(true);
    sc.setTranslatesAutoresizingMaskIntoConstraints(false);
    // The older of the two text engines: it cuts long lines off where they are told to end.
    let t = NSTextView::textViewUsingTextLayoutManager(false, m);
    t.setFrame(area(300.0, 300.0));
    t.setMinSize(size(0.0, 0.0));
    t.setMaxSize(size(1.0e7, 1.0e7));
    t.setVerticallyResizable(true);
    t.setHorizontallyResizable(false);
    t.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    if let Some(c) = unsafe { t.textContainer() } {
        c.setContainerSize(size(300.0 - inset * 2.0, 1.0e7));
        c.setWidthTracksTextView(true);
    }
    if let Some(l) = unsafe { t.layoutManager() } {
        // Only what is on screen is laid out at first, however long the text.
        l.setAllowsNonContiguousLayout(true);
    }
    t.setEditable(false);
    t.setSelectable(picks);
    t.setDrawsBackground(false);
    t.setTextContainerInset(size(inset, inset));
    sc.setDocumentView(Some(&t));
    (sc, t)
}

pub fn show_text(t: &NSTextView, a: &NSAttributedString) {
    if let Some(st) = unsafe { t.textStorage() } {
        st.setAttributedString(a);
    }
    unsafe { t.scrollToBeginningOfDocument(None) };
}

// ---- buttons and what they do -----------------------------------------------------------------------------------------

type Does = Box<dyn Fn(&AnyObject)>;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieHook"]
    #[ivars = Does]
    struct Hook;

    unsafe impl NSObjectProtocol for Hook {}

    impl Hook {
        #[unsafe(method(fire:))]
        fn fire(&self, from: Option<&AnyObject>) {
            if let Some(o) = from {
                // What it does can take the control itself away, and this with it. Both stay until it is over.
                let _both = (self.retain(), o.retain());
                guard("a button", || (self.ivars())(o));
            }
        }
    }
);

static KEPT_BY: u8 = 0;

/// Runs `f` when this control (or menu item, or toolbar item) is used. It lives as long as the control does.
pub fn on(o: &AnyObject, f: impl Fn(&AnyObject) + 'static) {
    let h = Hook::alloc(mtm()).set_ivars(Box::new(f) as Does);
    let h: Retained<Hook> = unsafe { msg_send![super(h), init] };
    unsafe {
        let _: () = msg_send![o, setTarget: &*h];
        let _: () = msg_send![o, setAction: sel!(fire:)];
        objc2::ffi::objc_setAssociatedObject(o as *const AnyObject as *mut AnyObject, (&raw const KEPT_BY).cast(), Retained::as_ptr(&h) as *mut AnyObject, objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
}

pub fn button(t: &str, f: impl Fn() + 'static) -> Retained<NSButton> {
    let b = unsafe { NSButton::buttonWithTitle_target_action(&s(t), None, None, mtm()) };
    b.setTranslatesAutoresizingMaskIntoConstraints(false);
    on(&b, move |_| f());
    b
}

/// A symbol to press, with the words VoiceOver and the pointer show.
pub fn symbol_button(name: &str, say: &str, f: impl Fn() + 'static) -> Retained<NSButton> {
    let b = unsafe { NSButton::buttonWithImage_target_action(&symbol(name, say), None, None, mtm()) };
    b.setBordered(false);
    b.setToolTip(Some(&s(say)));
    b.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    b.setTranslatesAutoresizingMaskIntoConstraints(false);
    on(&b, move |_| f());
    b
}

pub fn menu_item(m: &NSMenu, t: &str, f: impl Fn() + 'static) -> Retained<NSMenuItem> {
    let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm()), &s(t), None, &s("")) };
    on(&i, move |_| f());
    m.addItem(&i);
    i
}

// ---- tables ----------------------------------------------------------------------------------------------------------------

type View = Retained<NSView>;
type Writer = Retained<ProtocolObject<dyn NSPasteboardWriting>>;

/// What a table asks for and tells. Only the parts that are set count as answered.
pub struct Rows {
    pub count: Box<dyn Fn() -> usize>,
    pub view: Box<dyn Fn(&NSTableView, usize) -> Option<View>>,
    pub height: Option<Box<dyn Fn(usize) -> f64>>,
    /// Rows that are only headings and can't be chosen.
    pub head: Option<Box<dyn Fn(usize) -> bool>>,
    /// macOS draws the headings its own way, as in a sidebar.
    pub grouped: bool,
    pub picked: Option<Box<dyn Fn()>>,
    pub drag: Option<Box<dyn Fn(usize) -> Option<Writer>>>,
    /// Whether a row takes what is dragged over it, and taking it.
    pub drop: Option<Box<dyn Fn(usize, Option<&NSPasteboard>) -> bool>>,
    /// The chosen row keeps the accent colour although its window is not the one being typed in.
    pub lit: bool,
}

impl Rows {
    pub fn new(count: impl Fn() -> usize + 'static, view: impl Fn(&NSTableView, usize) -> Option<View> + 'static) -> Rows {
        Rows { count: Box::new(count), view: Box::new(view), height: None, head: None, grouped: false, picked: None, drag: None, drop: None, lit: false }
    }
}

define_class!(
    #[unsafe(super(NSTableRowView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieLitRow"]
    pub struct LitRow;

    unsafe impl NSObjectProtocol for LitRow {}

    impl LitRow {
        #[unsafe(method(isEmphasized))]
        fn is_emphasized(&self) -> bool {
            true
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieRows"]
    #[ivars = Rows]
    pub struct Source;

    unsafe impl NSObjectProtocol for Source {}

    impl Source {
        /// A table only asks what its source says it can answer.
        #[unsafe(method(respondsToSelector:))]
        fn responds(&self, what: Option<Sel>) -> bool {
            match what.and_then(|w| answers(self.ivars(), w)) {
                Some(yes) => yes,
                None => unsafe { msg_send![super(self), respondsToSelector: what] },
            }
        }
    }

    unsafe impl NSControlTextEditingDelegate for Source {}

    unsafe impl NSTableViewDataSource for Source {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _t: &NSTableView) -> NSInteger {
            guard("rows", || (self.ivars().count)()).unwrap_or(0) as NSInteger
        }
        #[unsafe(method_id(tableView:pasteboardWriterForRow:))]
        fn writer(&self, _t: &NSTableView, row: NSInteger) -> Option<Writer> {
            guard("dragging", || self.ivars().drag.as_ref().and_then(|d| d(row as usize))).flatten()
        }
        #[unsafe(method(tableView:validateDrop:proposedRow:proposedDropOperation:))]
        fn validate_drop(&self, _t: &NSTableView, _i: &ProtocolObject<dyn NSDraggingInfo>, row: NSInteger, op: NSTableViewDropOperation) -> NSDragOperation {
            let ok = op == NSTableViewDropOperation::On && row >= 0 && guard("dragging", || self.ivars().drop.as_ref().is_some_and(|d| d(row as usize, None))).unwrap_or(false);
            if ok { NSDragOperation::Copy } else { NSDragOperation::None }
        }
        #[unsafe(method(tableView:acceptDrop:row:dropOperation:))]
        fn accept_drop(&self, _t: &NSTableView, i: &ProtocolObject<dyn NSDraggingInfo>, row: NSInteger, _op: NSTableViewDropOperation) -> bool {
            row >= 0 && guard("dropping", || self.ivars().drop.as_ref().is_some_and(|d| d(row as usize, Some(&i.draggingPasteboard())))).unwrap_or(false)
        }
    }

    unsafe impl NSTableViewDelegate for Source {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view_for(&self, t: &NSTableView, _c: Option<&NSTableColumn>, row: NSInteger) -> Option<View> {
            guard("a row", || (self.ivars().view)(t, row as usize)).flatten()
        }
        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row_view(&self, t: &NSTableView, _row: NSInteger) -> Option<Retained<NSTableRowView>> {
            guard("a row", || lit_row(t))
        }
        #[unsafe(method(tableView:heightOfRow:))]
        fn height_of(&self, _t: &NSTableView, row: NSInteger) -> f64 {
            // Zero or less would stop the app here.
            guard("a row", || self.ivars().height.as_ref().map_or(24.0, |h| h(row as usize))).unwrap_or(24.0).max(1.0)
        }
        #[unsafe(method(tableView:isGroupRow:))]
        fn is_group(&self, _t: &NSTableView, row: NSInteger) -> bool {
            guard("a row", || self.ivars().head.as_ref().is_some_and(|h| h(row as usize))).unwrap_or(false)
        }
        #[unsafe(method(tableView:shouldSelectRow:))]
        fn should_select(&self, _t: &NSTableView, row: NSInteger) -> bool {
            !guard("a row", || self.ivars().head.as_ref().is_some_and(|h| h(row as usize))).unwrap_or(false)
        }
        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, _n: &NSNotification) {
            guard("choosing a row", || {
                if let Some(f) = &self.ivars().picked {
                    f()
                }
            });
        }
    }
);

/// Whether a source answers one of the questions that not every table wants answered.
fn answers(i: &Rows, what: Sel) -> Option<bool> {
    if what == sel!(tableView:heightOfRow:) {
        Some(i.height.is_some())
    } else if what == sel!(tableView:isGroupRow:) {
        Some(i.grouped && i.head.is_some())
    } else if what == sel!(tableView:shouldSelectRow:) {
        Some(i.head.is_some())
    } else if what == sel!(tableView:pasteboardWriterForRow:) {
        Some(i.drag.is_some())
    } else if what == sel!(tableView:validateDrop:proposedRow:proposedDropOperation:) || what == sel!(tableView:acceptDrop:row:dropOperation:) {
        Some(i.drop.is_some())
    } else if what == sel!(tableView:rowViewForRow:) {
        Some(i.lit)
    } else {
        None
    }
}

fn lit_row(t: &NSTableView) -> Retained<NSTableRowView> {
    let name = s("lit");
    if let Some(v) = unsafe { t.makeViewWithIdentifier_owner(&name, None) }.and_then(|v| v.downcast::<NSTableRowView>().ok()) {
        return v;
    }
    let v = LitRow::alloc(mtm()).set_ivars(());
    let v: Retained<LitRow> = unsafe { msg_send![super(v), initWithFrame: NSRect::ZERO] };
    v.setIdentifier(Some(&name));
    Retained::into_super(v)
}

/// What lies between the glass and the words, so that they can be read over anything.
pub fn veil(radius: f64) -> Retained<NSBox> {
    let b = NSBox::initWithFrame(NSBox::alloc(mtm()), area(100.0, 30.0));
    b.setBoxType(NSBoxType::Custom);
    b.setTitlePosition(NSTitlePosition::NoTitle);
    b.setBorderWidth(0.0);
    b.setCornerRadius(radius);
    b.setFillColor(&shades((250, 250, 252, 0.50), (28, 28, 32, 0.50)));
    b
}

/// Thin bars that lie over the text and only show while it moves, whatever kind of mouse there is. For
/// panels: a bar that is always there would take room from the names.
pub fn slim(sc: &NSScrollView) {
    sc.setScrollerStyle(NSScrollerStyle::Overlay);
    sc.setAutohidesScrollers(true);
}

/// How a table behaves with the mouse and keys.
#[derive(Default)]
pub struct Ways {
    /// Every press goes here at once, with the row. For lists in panels that never take the keyboard.
    pub press: Option<Box<dyn Fn(usize)>>,
    /// True when the key was used.
    pub key: Option<Box<dyn Fn(u16) -> bool>>,
    /// Set while the column is being fitted, since that sizes the table too.
    pub fitting: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSTableView, NSControl, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieTable"]
    #[ivars = Ways]
    pub struct Table;

    unsafe impl NSObjectProtocol for Table {}

    impl Table {
        /// The one column always takes the whole width. macOS leaves it at 100 points otherwise.
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, z: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: z] };
            if !self.ivars().fitting.replace(true) {
                guard("a column", || self.fit());
                self.ivars().fitting.set(false);
            }
        }
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            self.ivars().press.is_some()
        }
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            self.ivars().press.is_none()
        }
        /// In a panel, a click on a picture or a word in a row is a click on the row.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, p: NSPoint) -> Option<Retained<NSView>> {
            let v: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: p] };
            let me: &NSView = self;
            if v.is_some() && self.ivars().press.is_some() { Some(me.retain()) } else { v }
        }
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            match &self.ivars().press {
                Some(f) => {
                    let row = self.rowAtPoint(self.convertPoint_fromView(e.locationInWindow(), None));
                    if row >= 0 {
                        guard("a click", || f(row as usize));
                    }
                }
                None => unsafe { msg_send![super(self), mouseDown: e] },
            }
        }
        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            let bare = !e.modifierFlags().intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option);
            let used = bare && self.ivars().key.as_ref().is_some_and(|f| guard("a key", || f(e.keyCode())).unwrap_or(false));
            if !used {
                let _: () = unsafe { msg_send![super(self), keyDown: e] };
            }
        }
    }
);

impl Table {
    pub fn fit(&self) {
        if self.numberOfColumns() > 0 {
            self.sizeLastColumnToFit();
        }
    }
    /// How much of the list's width its column leaves unused.
    pub fn unused(&self) -> f64 {
        self.tableColumns().firstObject().map_or(0.0, |c| self.bounds().size.width - c.width())
    }
}

pub struct List {
    pub table: Retained<Table>,
    pub scroll: Retained<NSScrollView>,
    /// The table does not keep its source alive itself.
    _source: Retained<Source>,
}

/// A table with one column in a scroll view.
pub fn list(style: NSTableViewStyle, ways: Ways, rows: Rows) -> List {
    let m = mtm();
    let t = Table::alloc(m).set_ivars(ways);
    let t: Retained<Table> = unsafe { msg_send![super(t), initWithFrame: area(300.0, 300.0)] };
    let col = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(m), &s("one"));
    col.setResizingMask(NSTableColumnResizingOptions::AutoresizingMask);
    col.setMinWidth(40.0);
    col.setMaxWidth(10_000.0);
    t.addTableColumn(&col);
    t.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::LastColumnOnlyAutoresizingStyle);
    t.setHeaderView(None);
    t.setStyle(style);
    t.setBackgroundColor(&NSColor::clearColor());
    t.setUsesAlternatingRowBackgroundColors(false);
    t.setIntercellSpacing(size(0.0, 0.0));
    t.setFloatsGroupRows(false);
    t.setAllowsColumnReordering(false);
    t.setAllowsColumnResizing(false);
    let source = Source::alloc(m).set_ivars(rows);
    let source: Retained<Source> = unsafe { msg_send![super(source), init] };
    unsafe {
        t.setDataSource(Some(ProtocolObject::from_ref(&*source)));
        t.setDelegate(Some(ProtocolObject::from_ref(&*source)));
    }
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(m), area(300.0, 300.0));
    scroll.setDocumentView(Some(&t));
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setBorderType(NSBorderType::NoBorder);
    scroll.setTranslatesAutoresizingMaskIntoConstraints(false);
    t.fit();
    List { table: t, scroll, _source: source }
}

impl List {
    /// Chooses a row and brings it into view.
    pub fn select(&self, row: Option<usize>, show: bool) {
        match row {
            Some(r) if (r as NSInteger) < self.table.numberOfRows() => {
                if self.table.selectedRow() != r as NSInteger {
                    self.table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(r), false);
                }
                if show {
                    self.table.scrollRowToVisible(r as NSInteger);
                }
            }
            _ => unsafe { self.table.deselectAll(None) },
        }
    }
    /// The rows on screen, for bringing only those up to date.
    pub fn on_screen(&self) -> std::ops::Range<usize> {
        let r = self.table.rowsInRect(self.table.visibleRect());
        r.location..r.location + r.length
    }
    pub fn cell<T: ClassType>(&self, row: usize) -> Option<Retained<T>>
    where
        T: objc2::DowncastTarget,
    {
        self.table.viewAtColumn_row_makeIfNecessary(0, row as NSInteger, false)?.downcast::<T>().ok()
    }
}

/// A view to use again for another row, or a new one.
pub fn reuse<T: objc2::DowncastTarget + ClassType>(t: &NSTableView, name: &str, make: impl FnOnce() -> Retained<T>) -> Retained<T>
where
    T: AsRef<NSView>,
{
    if let Some(v) = unsafe { t.makeViewWithIdentifier_owner(&s(name), None) }.and_then(|v| v.downcast::<T>().ok()) {
        return v;
    }
    let v = make();
    v.as_ref().setIdentifier(Some(&s(name)));
    v
}

// ---- the back of floating panels --------------------------------------------------------------------------------------------

/// What a floating panel stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    /// The system's glass, from macOS 26.
    Glass,
    /// The system's blur, before that or when asked for.
    Frosted,
}

pub fn glass_here() -> bool {
    has_class(c"NSGlassEffectView")
}

/// Puts `holder` on a rounded see-through back made by macOS and gives back the view for the window.
pub fn backed(holder: &NSView, z: NSSize, radius: f64, glass: bool) -> (Retained<NSView>, Back) {
    let m = mtm();
    holder.removeFromSuperview();
    holder.setTranslatesAutoresizingMaskIntoConstraints(false);
    if glass && glass_here() {
        let made = guard("glass", || {
            let g = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(m), area(z.width, z.height));
            g.setCornerRadius(radius);
            // Only what is inside as its content is sure to stand above the glass.
            g.setContentView(Some(holder));
            holder.topAnchor().constraintEqualToAnchor(&g.topAnchor()).setActive(true);
            holder.leadingAnchor().constraintEqualToAnchor(&g.leadingAnchor()).setActive(true);
            holder.bottomAnchor().constraintEqualToAnchor(&g.bottomAnchor()).setActive(true);
            holder.trailingAnchor().constraintEqualToAnchor(&g.trailingAnchor()).setActive(true);
            g
        });
        if let Some(g) = made {
            return (Retained::into_super(g), Back::Glass);
        }
        holder.removeFromSuperview();
    }
    let v = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(m), area(z.width, z.height));
    v.setMaterial(NSVisualEffectMaterial::Popover);
    v.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    v.setState(NSVisualEffectState::Active);
    // Rounded by its layer. A mask picture would do it too, but macOS ends the app when it does not like how
    // that picture is set to stretch, and the two values for that are swapped in the bindings used here.
    v.setWantsLayer(true);
    if let Some(l) = v.layer() {
        l.setCornerRadius(radius);
        l.setCornerCurve(unsafe { kCACornerCurveContinuous });
        l.setMasksToBounds(true);
    }
    pin(holder, &v, 0.0, 0.0, 0.0, 0.0);
    if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast() {
        if let Some(l) = v.layer() {
            l.setBorderWidth(1.0);
            l.setBorderColor(Some(&NSColor::labelColor().colorWithAlphaComponent(0.5).CGColor()));
        }
    }
    (Retained::into_super(v), Back::Frosted)
}

/// macOS draws glass and chosen rows in grey while a window is not the one being typed in, and the list
/// never is: your app keeps the keyboard. A window decides this by asking itself a few yes-or-no questions.
/// Where this macOS has those questions, `class` is taught to answer yes. Returns the ones it found.
pub fn stay_lit(class: &AnyClass) -> Vec<&'static str> {
    unsafe extern "C-unwind" fn yes(_: &AnyObject, _: Sel) -> Bool {
        Bool::YES
    }
    let window = NSWindow::class();
    let mut found = vec![];
    for (name, c) in [("hasKeyAppearance", c"hasKeyAppearance"), ("hasMainAppearance", c"hasMainAppearance"), ("_hasActiveAppearance", c"_hasActiveAppearance"), ("_hasKeyAppearance", c"_hasKeyAppearance")] {
        let what = Sel::register(c);
        let Some(m) = window.instance_method(what) else { continue };
        let kind = unsafe { objc2::ffi::method_getTypeEncoding(m) };
        if kind.is_null() {
            continue;
        }
        let kind = unsafe { std::ffi::CStr::from_ptr(kind) };
        // Only a question that takes nothing and answers yes or no.
        if m.arguments_count() != 2 || !matches!(kind.to_bytes().first(), Some(b'B' | b'c')) {
            continue;
        }
        let imp: objc2::runtime::Imp = unsafe { std::mem::transmute(yes as unsafe extern "C-unwind" fn(&AnyObject, Sel) -> Bool) };
        if unsafe { objc2::ffi::class_addMethod(class as *const AnyClass as *mut AnyClass, what, imp, kind.as_ptr()) }.as_bool() {
            found.push(name);
        }
    }
    found
}

// ---- looking over what was built ----------------------------------------------------------------------------------------------

/// Goes through a window's controls and tells what looks wrong: places macOS could not work out, text cut
/// off that should not be, controls hanging outside their parent. For the report, since nobody can see it from afar.
pub fn look_over(v: &NSView) -> Vec<String> {
    let mut bad = vec![];
    walk(v, &mut bad, 0);
    bad.sort();
    bad.dedup();
    bad
}

/// Every list inside a view that is not hidden.
pub fn tables(v: &NSView) -> Vec<Retained<Table>> {
    if v.isHidden() {
        return vec![];
    }
    if let Some(t) = v.downcast_ref::<Table>() {
        return vec![t.retain()];
    }
    v.subviews().iter().flat_map(|c| tables(&c)).collect()
}

fn walk(v: &NSView, bad: &mut Vec<String>, deep: usize) {
    if v.isHidden() || deep > 40 {
        return;
    }
    let class = v.class().name().to_string_lossy().into_owned();
    let name = v.identifier().map_or(class.clone(), |i| format!("{class} {i}"));
    if v.hasAmbiguousLayout() {
        bad.push(format!("no sure place: {name}"));
    }
    let b = v.frame();
    if let Some(p) = unsafe { v.superview() } {
        let o = p.bounds();
        // What scrolls is larger than where it stands, and a button's inner words are macOS's own matter.
        let own = ["NSScroll", "NSClip", "_NS", "NSTable", "NSText", "NSButtonText", "MagpieTable", "MagpieGrid"].iter().any(|x| class.starts_with(x));
        if !own && v.downcast_ref::<NSControl>().is_some() && b.size.width > 0.0 && (b.origin.x < -2.0 || b.origin.x + b.size.width > o.size.width + 2.0 || b.origin.y < -2.0 || b.origin.y + b.size.height > o.size.height + 2.0) {
            bad.push(format!("sticks out: {name}"));
        }
    }
    if let Some(t) = v.downcast_ref::<NSButton>() {
        let need = t.intrinsicContentSize().width;
        if b.size.width + 1.0 < need {
            bad.push(format!("cut short by {:.0}: a button", need - b.size.width));
        }
    }
    for c in v.subviews().iter() {
        walk(&c, bad, deep + 1);
    }
}
