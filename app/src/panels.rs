//! What floats above other apps: the back every panel stands on, the full-size look, kept references, and
//! the small bar. The list itself is in `paste_list`.
use crate::app::{self, store};
use crate::kit::*;
use crate::media;
use crate::sys::need;
use crate::util::{guard, in_background, on_main, on_main_after, Carry};
use magpie_core::engine::*;
use magpie_core::keys::{self, Act};
use magpie_core::library::full_text;
use magpie_core::model::*;
use magpie_core::settings::Look;
use magpie_core::ui::list;
use magpie_core::ui::page::{self, Ink, Style};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_pdf_kit::{PDFDisplayMode, PDFView};
use objc2_quartz_core::*;
use objc2_quick_look_ui::{QLPreviewView, QLPreviewViewStyle};
use std::cell::{Cell, OnceCell, RefCell};

pub struct PanelIvars {
    /// Only true when Magpie has no permission to hear keys: then the panel itself takes the keyboard.
    keys: Cell<bool>,
    /// A window of its own, kept on screen, in which text can be selected and copied.
    own: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpiePanel"]
    #[ivars = PanelIvars]
    pub struct Panel;

    unsafe impl NSObjectProtocol for Panel {}

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            self.ivars().keys.get() || self.ivars().own.get()
        }
        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            if self.ivars().keys.get() {
                self.key(e);
            } else {
                let _: () = unsafe { msg_send![super(self), keyDown: e] };
            }
        }
        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, e: &NSEvent) -> bool {
            let mine = self.ivars().keys.get();
            if mine {
                self.key(e);
            }
            mine || unsafe { msg_send![super(self), performKeyEquivalent: e] }
        }
        #[unsafe(method(keyUp:))]
        fn key_up(&self, e: &NSEvent) {
            if self.ivars().keys.get() {
                let code = e.keyCode();
                app::act(move |en, t| en.event(Ev::Up { code }, t).fx);
            } else {
                let _: () = unsafe { msg_send![super(self), keyUp: e] };
            }
        }
    }
);

impl Panel {
    fn new(mtm: MainThreadMarker, w: f64, h: f64, style: NSWindowStyleMask) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PanelIvars { keys: Cell::new(false), own: Cell::new(false) });
        let r = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));
        let p: Retained<Self> = unsafe { msg_send![super(this), initWithContentRect: r, styleMask: style, backing: NSBackingStoreType::Buffered, defer: true] };
        unsafe { p.setReleasedWhenClosed(false) };
        p.setHidesOnDeactivate(false);
        p.setFloatingPanel(true);
        p
    }
    /// Only when Magpie has no permission to hear keys does the panel take the keyboard itself.
    pub fn takes_keys(&self, on: bool) {
        self.ivars().keys.set(on);
    }
    fn key(&self, e: &NSEvent) {
        let f = e.modifierFlags();
        let mods = Mods {
            cmd: f.contains(NSEventModifierFlags::Command),
            shift: f.contains(NSEventModifierFlags::Shift),
            opt: f.contains(NSEventModifierFlags::Option),
            ctrl: f.contains(NSEventModifierFlags::Control),
        };
        let code = e.keyCode();
        let ch = e.characters().and_then(|s| s.to_string().chars().next());
        let repeat = e.isARepeat();
        app::act(move |en, t| en.event(Ev::Down { code, ch, mods, repeat }, t).fx);
    }
}

// ---- light, dark and movement ----------------------------------------------------------------------------------------

/// Light or dark for the whole app: the person's choice here, or whatever the Mac is set to.
pub fn use_look() {
    let look = app::with(|e| e.cfg.look).unwrap_or_default();
    let a = unsafe {
        match look {
            Look::System => None,
            Look::Light => NSAppearance::appearanceNamed(NSAppearanceNameAqua),
            Look::Dark => NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua),
        }
    };
    NSApplication::sharedApplication(mtm()).setAppearance(a.as_deref());
}

/// Whether things may move: the person's choice here, and the Mac's own Reduce Motion.
pub fn motion() -> bool {
    app::with(|e| e.cfg.motion).unwrap_or(true) && !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

// ---- a floating panel --------------------------------------------------------------------------------------------------

/// A borderless panel on the system's own glass or blur. What it shows goes in `holder`.
pub struct Float {
    pub panel: Retained<Panel>,
    pub holder: Retained<NSView>,
    radius: f64,
    back: Cell<Back>,
    veil: Retained<NSBox>,
}

impl Float {
    pub fn new(w: f64, h: f64, radius: f64) -> Float {
        let m = mtm();
        let panel = Panel::new(m, w, h, NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
        panel.setLevel(NSPopUpMenuWindowLevel);
        // On every desktop, and over apps that fill the screen.
        panel.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        let holder = plain(m);
        holder.setWantsLayer(true);
        let veil = veil(radius);
        pin(&veil, &holder, 0.0, 0.0, 0.0, 0.0);
        let f = Float { panel, holder, radius, back: Cell::new(Back::Frosted), veil };
        f.dress();
        f
    }

    /// Puts the back under what the panel shows. Done again when the person or the Mac changes how it should look.
    pub fn dress(&self) {
        let frosted = crate::guardian::plain() || app::with(|e| e.cfg.frosted).unwrap_or(false);
        // The old glass lets go first, so that it can't take the content with it later.
        if glass_here() {
            let old = self.panel.contentView().and_then(|v| v.subviews().firstObject());
            if let Some(g) = old.and_then(|v| v.downcast::<NSGlassEffectView>().ok()) {
                g.setContentView(None);
            }
        }
        let (v, back) = backed(&self.holder, self.panel.frame().size, self.radius, !frosted);
        // In a plain view of its own, so macOS never takes the window's shape from it.
        let host = plain(mtm());
        host.setFrame(area(self.panel.frame().size.width, self.panel.frame().size.height));
        host.setTranslatesAutoresizingMaskIntoConstraints(true);
        host.setWantsLayer(true);
        pin(&v, &host, 0.0, 0.0, 0.0, 0.0);
        self.panel.setContentView(Some(&host));
        self.veil.setHidden(back != Back::Glass);
        self.back.set(back);
    }

    pub fn back(&self) -> Back {
        self.back.get()
    }

    pub fn place(&self, w: f64, h: f64, up: f64) {
        let s = screen();
        let x = s.origin.x + (s.size.width - w) / 2.0;
        let y = s.origin.y + (s.size.height - h) * up;
        self.panel.setFrame_display(NSRect::new(NSPoint::new(x.round(), y.round()), size(w, h)), false);
    }

    /// Comes on screen, there and readable from the first moment.
    pub fn arrive(&self) {
        self.panel.orderFrontRegardless();
        self.panel.invalidateShadow();
        if !motion() {
            return;
        }
        if let Some(l) = self.holder.layer() {
            let a = CABasicAnimation::animationWithKeyPath(Some(ns_string!("opacity")));
            unsafe {
                a.setFromValue(Some(&NSNumber::new_f64(0.35)));
                a.setToValue(Some(&NSNumber::new_f64(1.0)));
            }
            a.setDuration(0.10);
            l.addAnimation_forKey(&a, Some(ns_string!("show")));
        }
    }
}

/// The part of the screen that is free to use, on the screen being worked on.
pub fn screen() -> NSRect {
    let m = mtm();
    // macOS calls the screen with the window you type in the main one.
    let at = NSScreen::mainScreen(m).or_else(|| {
        let p = NSEvent::mouseLocation();
        NSScreen::screens(m).iter().find(|s| {
            let f = s.frame();
            p.x >= f.origin.x && p.x < f.origin.x + f.size.width && p.y >= f.origin.y && p.y <= f.origin.y + f.size.height
        })
    });
    at.map(|s| s.visibleFrame()).unwrap_or(area(1280.0, 800.0))
}

struct Looker {
    float: Float,
    stage: Retained<NSView>,
    name: Retained<NSTextField>,
    hint: Retained<NSTextField>,
    shown: Cell<Option<ItemId>>,
}

struct Pill {
    float: Float,
    row: Retained<NSStackView>,
    spin: Retained<NSProgressIndicator>,
    number: Retained<NSTextField>,
    title: Retained<NSTextField>,
    under: Retained<NSTextField>,
    far: Retained<NSTextField>,
    turn: Cell<u64>,
}

struct All {
    pill: Pill,
    looker: Looker,
    kept: RefCell<Vec<(ItemId, Retained<Panel>)>>,
}

thread_local! {
    static ALL: OnceCell<All> = const { OnceCell::new() };
    static LIT: RefCell<Vec<&'static str>> = const { RefCell::new(vec![]) };
}

fn all<R>(f: impl FnOnce(&All) -> R) -> Option<R> {
    ALL.with(|a| a.get().map(f))
}

/// The questions about being in front that this macOS let the panels answer.
pub fn lit() -> Vec<&'static str> {
    LIT.with(|l| l.borrow().clone())
}

pub fn build() {
    let found = if crate::guardian::plain() { vec![] } else { guard("keeping panels lit", || stay_lit(Panel::class())).unwrap_or_default() };
    LIT.with(|l| *l.borrow_mut() = found);
    let looker = {
        let float = Float::new(700.0, 500.0, 20.0);
        let stage = plain(mtm());
        let name = label("", Style::Headline, Ink::First);
        let hint = label("", Style::Small, Ink::Second);
        hint.setContentHuggingPriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
        hint.setContentCompressionResistancePriority_forOrientation(260.0, NSLayoutConstraintOrientation::Horizontal);
        let h = &float.holder;
        top(&stage, h, 12.0);
        left(&stage, h, 12.0);
        right(&stage, h, 12.0);
        bottom(&stage, h, 44.0);
        left(&name, h, 18.0);
        bottom(&name, h, 14.0);
        right(&hint, h, 18.0);
        bottom(&hint, h, 14.0);
        clear_of(&hint, &name, 16.0);
        Looker { float, stage, name, hint, shown: Cell::new(None) }
    };
    let pill = {
        let float = Float::new(300.0, 52.0, 26.0);
        let spin = NSProgressIndicator::initWithFrame(NSProgressIndicator::alloc(mtm()), area(16.0, 16.0));
        spin.setStyle(NSProgressIndicatorStyle::Spinning);
        spin.setControlSize(NSControlSize::Small);
        spin.setDisplayedWhenStopped(false);
        let number = label("", Style::Title, Ink::First);
        number.setTextColor(Some(&NSColor::controlAccentColor()));
        let title = label("", Style::Headline, Ink::First);
        let under = label("", Style::Small, Ink::Second);
        let far = label("", Style::Small, Ink::Second);
        for l in [&title, &under] {
            l.widthAnchor().constraintLessThanOrEqualToConstant(460.0).setActive(true);
        }
        for l in [&number, &far] {
            l.setContentCompressionResistancePriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
        }
        let words = stack(true, 1.0, &[&title, &under]);
        let row = stack(false, 12.0, &[&spin, &number, &words, &far]);
        left(&row, &float.holder, 20.0);
        middle(&row, &float.holder);
        Pill { float, row, spin, number, title, under, far, turn: Cell::new(0) }
    };
    ALL.with(|c| {
        let _ = c.set(All { pill, looker, kept: RefCell::default() });
    });
}

/// The person chose another back, or the Mac's own display settings changed.
pub fn dress_again() {
    all(|a| {
        a.pill.float.dress();
        a.looker.float.dress();
    });
    crate::paste_list::dress_again();
}

// ---- the small bar ------------------------------------------------------------------------------------------

struct Say<'a> {
    spin: bool,
    number: &'a str,
    title: &'a str,
    under: &'a str,
    far: &'a str,
}

fn pill(w: Say) -> u64 {
    all(|a| {
        let p = &a.pill;
        p.turn.set(p.turn.get() + 1);
        p.spin.setHidden(!w.spin);
        unsafe {
            if w.spin { p.spin.startAnimation(None) } else { p.spin.stopAnimation(None) }
        }
        for (l, t) in [(&p.number, w.number), (&p.title, w.title), (&p.under, w.under), (&p.far, w.far)] {
            l.setHidden(t.is_empty());
            set_text(l, t);
        }
        let z = p.row.fittingSize();
        let there = p.float.panel.isVisible();
        p.float.place((z.width + 40.0).max(120.0).ceil(), if w.under.is_empty() { 44.0 } else { 56.0 }, 0.08);
        if there {
            p.float.panel.invalidateShadow();
        } else {
            p.float.arrive();
        }
        p.turn.get()
    })
    .unwrap_or(0)
}

pub fn hide_pill() {
    all(|a| {
        a.pill.turn.set(a.pill.turn.get() + 1);
        a.pill.float.panel.orderOut(None);
        unsafe { a.pill.spin.stopAnimation(None) };
    });
}

pub fn busy(what: Option<&str>) {
    match what {
        Some(w) => {
            pill(Say { spin: true, number: "", title: w, under: "", far: "" });
        }
        None => queue(),
    }
}

/// A short message that goes away by itself.
pub fn flash(what: &str) {
    let n = pill(Say { spin: false, number: "", title: what, under: "", far: "" });
    on_main_after(2200, move || {
        if all(|a| a.pill.turn.get()) == Some(n) {
            queue();
        }
    });
}

/// Shows the one-by-one bar while it is in use, and nothing otherwise.
pub fn queue() {
    match app::with(|e| e.queue.as_ref().and_then(|q| list::queue(q, &e.cfg.keys.main.text()))).flatten() {
        Some((n, title, under, far)) => {
            pill(Say { spin: false, number: &n.to_string(), title: &title, under: &under, far: &format!("{far}\nEsc stops") });
        }
        None => hide_pill(),
    }
}

// ---- the full-size look, and references kept on screen -----------------------------------------------------------

/// The size that shows this entry well, within `max`.
fn good_size(it: &Item, max: NSSize) -> NSSize {
    let fit = |w: f64, h: f64| {
        let k = (max.width / w).min(max.height / h).min(1.0);
        size((w * k).max(320.0).min(max.width), (h * k).max(200.0).min(max.height))
    };
    match it.kind {
        Kind::Image => match it.pixels {
            // Screenshots hold two pixels per point on most Macs.
            Some((w, h)) if w > 1400 => fit(w as f64 / 2.0, h as f64 / 2.0),
            Some((w, h)) => fit(w as f64, h as f64),
            None => fit(900.0, 600.0),
        },
        Kind::Pdf => fit(720.0, 940.0),
        Kind::Files => fit(980.0, 720.0),
        Kind::Color => fit(420.0, 300.0),
        _ => {
            let lines = it.text.lines().map(|l| 1 + l.chars().count() / 90).sum::<usize>() as f64;
            fit(760.0, (lines * 20.0 + 50.0).clamp(200.0, 760.0))
        }
    }
}

/// A view of the real thing: scrolling text, a picture, a live PDF, or whatever Quick Look shows for a file.
/// `closes` lets a playing video stop with its window.
pub fn view_of(it: &Item, z: NSSize, closes: bool) -> Retained<NSView> {
    let m = mtm();
    let r = NSRect::new(NSPoint::new(0.0, 0.0), z);
    let v: Retained<NSView> = match it.kind {
        Kind::Files if it.files.len() == 1 && need("QuickLookUI") => {
            let q = unsafe { QLPreviewView::initWithFrame_style(QLPreviewView::alloc(m), r, QLPreviewViewStyle::Normal) };
            match q {
                Some(q) => unsafe {
                    q.setShouldCloseWithWindow(closes);
                    let u = NSURL::fileURLWithPath(&s(&it.files[0]));
                    q.setPreviewItem(Some(ProtocolObject::from_ref(&*u)));
                    Retained::into_super(q)
                },
                None => text_of(&it.files[0], false),
            }
        }
        Kind::Image => {
            let v = NSImageView::initWithFrame(NSImageView::alloc(m), r);
            v.setImageScaling(NSImageScaling::ScaleProportionallyDown);
            v.setEditable(false);
            for o in [NSLayoutConstraintOrientation::Horizontal, NSLayoutConstraintOrientation::Vertical] {
                v.setContentCompressionResistancePriority_forOrientation(1.0, o);
                v.setContentHuggingPriority_forOrientation(1.0, o);
            }
            let (it, keep) = (it.clone(), Carry(v.clone()));
            if let Some(st) = store() {
                in_background("full picture", move || {
                    let img = media::large(&it, &st, 4000).map(Carry);
                    on_main(move || {
                        let v = keep.take();
                        if let Some(cg) = img.map(Carry::take) {
                            v.setImage(Some(&NSImage::initWithCGImage_size(NSImage::alloc(), &cg, NSSize::ZERO)));
                        }
                    });
                });
            }
            Retained::into_super(Retained::into_super(v))
        }
        Kind::Pdf if need("PDFKit") => unsafe {
            let v = PDFView::initWithFrame(PDFView::alloc(m), r);
            v.setDisplayMode(PDFDisplayMode::SinglePageContinuous);
            v.setAutoScales(true);
            v.setBackgroundColor(&NSColor::clearColor());
            if let Some(d) = store().and_then(|s| media::bytes_of(it, &s)).and_then(|d| media::pdf(&d)) {
                v.setDocument(Some(&d));
            }
            Retained::into_super(v)
        },
        Kind::Text | Kind::Code => {
            let t = store().map(|s| full_text(it, &s)).unwrap_or_default();
            text_of(clip(&t, 400_000), it.kind == Kind::Code)
        }
        _ => {
            let p = crate::rows::PageView::new(true, z.width);
            p.show(&page::page(it));
            p.view.clone()
        }
    };
    v.setFrame(r);
    v.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    v
}

/// A long text to scroll through, select from and copy.
pub fn text_of(t: &str, code: bool) -> Retained<NSView> {
    let (sc, v) = reader(true, 10.0);
    {
        let paras = if code { page::code(t, 5000) } else { vec![page::Para { runs: vec![page::run(t, if t.chars().count() < 160 { Style::Title3 } else { Style::Body }, Ink::First)], after: 0.0, cut: false }] };
        show_text(&v, &styled(&paras, false));
    }
    Retained::into_super(sc)
}

/// Takes the views out again, and lets a preview stop what it plays.
pub fn empty(holder: &NSView) {
    for v in holder.subviews().iter() {
        // Asking about a class whose framework was never loaded would stop here, so check that first.
        if crate::sys::loaded("QuickLookUI") {
            if let Ok(q) = v.clone().downcast::<QLPreviewView>() {
                unsafe { q.close() };
            }
        }
        v.removeFromSuperview();
    }
}

pub fn look(on: bool) {
    if !on {
        return close_look();
    }
    let Some((it, place)) = app::with(|e| {
        let it = e.current().and_then(|i| e.lib.get(i)).cloned()?;
        let s = e.session.as_ref()?;
        Some((it, format!("{} of {}", s.sel + 1, s.rows.len())))
    })
    .flatten() else {
        return close_look();
    };
    let (main, space) = app::with(|e| (keys::name(e.cfg.keys.main.code), keys::name(e.cfg.keys.code(Act::Look)))).unwrap_or_default();
    all(|a| {
        let l = &a.looker;
        if l.shown.get() == Some(it.id) {
            return;
        }
        l.shown.set(Some(it.id));
        let sc = screen();
        let z = good_size(&it, size(sc.size.width * 0.72, sc.size.height * 0.78));
        empty(&l.stage);
        l.float.place(z.width + 24.0, z.height + 56.0, 0.5);
        pin(&view_of(&it, z, false), &l.stage, 0.0, 0.0, 0.0, 0.0);
        set_text(&l.name, &page::title(&it));
        set_text(&l.hint, &format!("{place}    {main} next    {space} close    {space} twice keeps it on screen"));
        if l.float.panel.isVisible() {
            l.float.panel.orderFrontRegardless();
            l.float.panel.invalidateShadow();
        } else {
            l.float.arrive();
        }
    });
}

pub fn close_look() {
    all(|a| {
        if a.looker.shown.take().is_some() {
            a.looker.float.panel.orderOut(None);
            empty(&a.looker.stage);
        }
    });
}

/// Opens a small window that stays above other apps until it is closed. Asked for again, it closes.
pub fn keep_on_screen(id: ItemId) {
    let open = all(|a| a.kept.borrow().iter().find(|k| k.0 == id && k.1.isVisible()).map(|k| k.1.clone())).flatten();
    if let Some(p) = open {
        return p.close();
    }
    let Some(it) = app::with(|e| e.lib.get(id).cloned()).flatten() else { return };
    let sc = screen();
    let z = good_size(&it, size(sc.size.width * 0.36, sc.size.height * 0.5));
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable | NSWindowStyleMask::UtilityWindow | NSWindowStyleMask::NonactivatingPanel;
    let p = Panel::new(mtm(), z.width, z.height, style);
    p.setTitle(&s(&page::title(&it).chars().take(60).collect::<String>()));
    p.setLevel(NSFloatingWindowLevel);
    p.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary);
    p.setBecomesKeyOnlyIfNeeded(true);
    p.ivars().own.set(true);
    p.setContentMinSize(size(200.0, 120.0));
    let v = view_of(&it, z, true);
    v.setTranslatesAutoresizingMaskIntoConstraints(true);
    p.setContentView(Some(&v));
    p.setContentSize(z);
    all(|a| {
        let mut k = a.kept.borrow_mut();
        // Ones the person closed are let go here.
        k.retain(|w| w.1.isVisible() || w.1.isMiniaturized());
        let step = (k.len() % 6) as f64 * 28.0;
        p.setFrameOrigin(NSPoint::new(sc.origin.x + sc.size.width - z.width - 24.0 - step, sc.origin.y + sc.size.height - z.height - 60.0 - step));
        k.push((id, p.clone()));
    });
    p.orderFrontRegardless();
}

/// For the report: which back the panels stand on.
pub fn back_in_use() -> Option<Back> {
    all(|a| a.pill.float.back())
}
