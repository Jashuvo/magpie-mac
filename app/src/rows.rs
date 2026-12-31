//! The row both lists use, and the pane that shows one entry.
use crate::app::store;
use crate::kit::{self, *};
use crate::media;
use crate::util::{in_background, on_main, Carry};
use magpie_core::model::ItemId;
use magpie_core::ui::list::Line;
use magpie_core::ui::page::{Art, Ink, Page, Style};
use magpie_core::ui::sym;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, OnceCell, RefCell};

// ---- a row ----------------------------------------------------------------------------------------------------

struct Parts {
    icon: Retained<NSImageView>,
    app: Retained<NSImageView>,
    title: Retained<NSTextField>,
    under: Retained<NSTextField>,
    pin: Retained<NSImageView>,
    mark: Retained<NSImageView>,
}

#[derive(Default)]
pub struct CellIvars {
    parts: OnceCell<Parts>,
    shown: RefCell<Option<Line>>,
    is_symbol: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSTableCellView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieCell"]
    #[ivars = CellIvars]
    pub struct LineCell;

    unsafe impl NSObjectProtocol for LineCell {}

    impl LineCell {
        /// macOS says here whether the row is chosen, so the words can stay readable on its colour.
        #[unsafe(method(setBackgroundStyle:))]
        fn set_background_style(&self, st: NSBackgroundStyle) {
            let _: () = unsafe { msg_send![super(self), setBackgroundStyle: st] };
            crate::util::guard("a row", || self.colours());
        }
        /// The Mac went from light to dark, or back.
        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn look_changed(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            crate::util::guard("a row", || self.colours());
        }
    }
);

impl LineCell {
    pub fn new() -> Retained<Self> {
        let c = Self::alloc(mtm()).set_ivars(CellIvars::default());
        let c: Retained<Self> = unsafe { msg_send![super(c), initWithFrame: area(300.0, 46.0)] };
        let icon = image_view(None);
        icon.setImageScaling(NSImageScaling::ScaleProportionallyDown);
        let app = image_view(None);
        app.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        let title = label("", Style::Body, Ink::First);
        let under = label("", Style::Small, Ink::Second);
        let pin_ = image_view(Some(&symbol_at(sym::PIN, 11.0)));
        let mark = image_view(None);
        wide(&icon, 32.0);
        tall(&icon, 32.0);
        wide(&app, 15.0);
        tall(&app, 15.0);
        left(&icon, &c, 4.0);
        middle(&icon, &c);
        c.addSubview(&app);
        app.trailingAnchor().constraintEqualToAnchor_constant(&icon.trailingAnchor(), 3.0).setActive(true);
        app.bottomAnchor().constraintEqualToAnchor_constant(&icon.bottomAnchor(), 3.0).setActive(true);
        let words = stack(true, 1.0, &[&title, &under]);
        c.addSubview(&words);
        middle(&words, &c);
        after(&words, &icon, 10.0);
        // The words give way, the signs at the end do not.
        for v in [&title, &under] {
            v.trailingAnchor().constraintLessThanOrEqualToAnchor(&words.trailingAnchor()).setActive(true);
        }
        let signs = stack(false, 6.0, &[&mark, &pin_]);
        c.addSubview(&signs);
        middle(&signs, &c);
        right(&signs, &c, 6.0);
        signs.leadingAnchor().constraintEqualToAnchor_constant(&words.trailingAnchor(), 8.0).setActive(true);
        tight(&signs);
        for v in [&*mark as &NSView, &pin_] {
            v.setContentCompressionResistancePriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
            v.setContentHuggingPriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
        }
        unsafe {
            c.setTextField(Some(&title));
            c.setImageView(Some(&icon));
        }
        let _ = c.ivars().parts.set(Parts { icon, app, title, under, pin: pin_, mark });
        c
    }

    pub fn show(&self, l: &Line) {
        if self.ivars().shown.borrow().as_ref() == Some(l) {
            return;
        }
        let Some(p) = self.ivars().parts.get() else { return };
        let (img, is_symbol) = kit::icon(&l.icon, 32.0);
        self.ivars().is_symbol.set(is_symbol);
        p.icon.setImage(Some(&img));
        let app = app_icon(&l.app_id, 16.0);
        p.app.setHidden(app.is_none());
        p.app.setImage(app.as_deref());
        p.pin.setHidden(!l.pinned);
        p.mark.setHidden(l.mark.is_none());
        // macOS has these up to 50.
        p.mark.setImage(l.mark.map(|n| symbol_at(&format!("{}.circle.fill", n.min(50)), 17.0)).as_deref());
        self.setAccessibilityLabel(Some(&s(&l.say())));
        *self.ivars().shown.borrow_mut() = Some(l.clone());
        self.colours();
    }

    fn colours(&self) {
        let Some(p) = self.ivars().parts.get() else { return };
        let l = self.ivars().shown.borrow();
        let Some(l) = l.as_ref() else { return };
        let on = self.backgroundStyle() == NSBackgroundStyle::Emphasized;
        let first = if on { NSColor::alternateSelectedControlTextColor() } else { ink(Ink::First) };
        let second = if on { first.colorWithAlphaComponent(0.8) } else { ink(Ink::Second) };
        let accent = if on { first.clone() } else { NSColor::controlAccentColor() };
        if l.found.is_empty() {
            p.title.setFont(Some(&font(Style::Body)));
            p.title.setTextColor(Some(&first));
            p.title.setStringValue(&s(&l.title));
        } else {
            // What was searched for stands out by weight, which can be seen on any colour.
            let cut = NSMutableParagraphStyle::new();
            cut.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            let a = unsafe { NSMutableAttributedString::initWithString_attributes(NSMutableAttributedString::alloc(), &s(&l.title), Some(&attrs(&font(Style::Body), &first, Some(&cut)))) };
            let bold = NSFont::boldSystemFontOfSize(font(Style::Body).pointSize());
            for (at, n) in &l.found {
                unsafe { a.addAttribute_value_range(NSFontAttributeName, &bold, NSRange::new(*at, *n)) };
            }
            p.title.setAttributedStringValue(&a);
        }
        p.under.setTextColor(Some(if l.noted { &accent } else { &second }));
        // Set anew even when it says the same, or it can stay drawn in the shade of the other look.
        p.under.setStringValue(&s(&l.under));
        p.icon.setContentTintColor(self.ivars().is_symbol.get().then_some(&*second));
        p.pin.setContentTintColor(Some(&accent));
        p.mark.setContentTintColor(Some(&accent));
    }
}

/// A row for `line`, made new or used again.
pub fn cell(t: &NSTableView, l: &Line) -> Retained<NSView> {
    let c: Retained<LineCell> = reuse(t, "line", LineCell::new);
    c.show(l);
    Retained::into_super(Retained::into_super(c))
}

// ---- large pictures -----------------------------------------------------------------------------------------------

#[derive(Default)]
struct Large(Vec<(ItemId, Option<Retained<NSImage>>)>);
thread_local!(static LARGE: RefCell<Large> = RefCell::default());

thread_local!(static WAIT: Cell<bool> = const { Cell::new(false) });

/// Makes pages without reading any large picture yet, for a list that may never be shown.
pub fn lightly<R>(f: impl FnOnce() -> R) -> R {
    let before = WAIT.with(|w| w.replace(true));
    let r = f();
    WAIT.with(|w| w.set(before));
    r
}

/// The entry's picture at a good size. The small one stands in until it has been read.
fn large(id: ItemId) -> Option<Retained<NSImage>> {
    if WAIT.with(|w| w.get()) {
        return small(id);
    }
    let known = LARGE.with(|c| c.borrow().0.iter().find(|l| l.0 == id).map(|l| l.1.clone()));
    if let Some(i) = known {
        return i.or_else(|| small(id));
    }
    LARGE.with(|c| {
        let v = &mut c.borrow_mut().0;
        if v.len() >= 8 {
            v.remove(0);
        }
        v.push((id, None));
    });
    let it = crate::app::with(|e| e.lib.get(id).cloned()).flatten();
    if let (Some(it), Some(st)) = (it, store()) {
        in_background("large picture", move || {
            let img = media::large(&it, &st, 1400).map(Carry);
            on_main(move || {
                if let Some(cg) = img.map(Carry::take) {
                    let i = NSImage::initWithCGImage_size(NSImage::alloc(), &cg, NSSize::ZERO);
                    LARGE.with(|c| {
                        if let Some(l) = c.borrow_mut().0.iter_mut().find(|l| l.0 == id) {
                            l.1 = Some(i);
                        }
                    });
                    crate::paste_list::picture_came(id);
                }
            });
        });
    }
    small(id)
}

fn small(id: ItemId) -> Option<Retained<NSImage>> {
    let b = crate::app::with(|e| e.lib.get(id).and_then(|i| i.thumb)).flatten()?;
    let d = store()?.get(b).ok()?;
    NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&d))
}

/// Lets go of the large pictures once nobody looks at them.
pub fn forget_large() {
    LARGE.with(|c| c.borrow_mut().0.clear());
}

// ---- one entry by itself ---------------------------------------------------------------------------------------------

/// Shows a page: a picture that fills the place, a few centred words, or a text that scrolls.
pub struct PageView {
    pub view: Retained<NSView>,
    picture: Retained<NSStackView>,
    picture_at: Retained<NSImageView>,
    caption: Retained<NSTextField>,
    mid: Retained<NSStackView>,
    mid_art: Retained<NSImageView>,
    mid_text: Retained<NSTextField>,
    text: Retained<NSView>,
    swatch: Retained<NSImageView>,
    swatch_tall: Retained<NSLayoutConstraint>,
    reader: Retained<NSTextView>,
    shown: RefCell<Option<Page>>,
}

impl PageView {
    /// `wide` is about how much room there is across, for the centred words.
    pub fn new(picks: bool, across: f64) -> PageView {
        let view = plain(mtm());
        let picture_at = image_view(None);
        for o in [NSLayoutConstraintOrientation::Horizontal, NSLayoutConstraintOrientation::Vertical] {
            // A large picture gets smaller rather than push its neighbours away.
            picture_at.setContentCompressionResistancePriority_forOrientation(1.0, o);
            picture_at.setContentHuggingPriority_forOrientation(1.0, o);
        }
        let caption = prose("", Style::Body, Ink::First, across - 24.0);
        caption.setAlignment(NSTextAlignment::Center);
        let picture = stack(true, 8.0, &[&picture_at, &caption]);
        picture.setAlignment(NSLayoutAttribute::CenterX);
        picture.setDistribution(NSStackViewDistribution::Fill);
        picture_at.widthAnchor().constraintEqualToAnchor(&picture.widthAnchor()).setActive(true);
        caption.widthAnchor().constraintLessThanOrEqualToAnchor(&picture.widthAnchor()).setActive(true);
        pin(&picture, &view, 10.0, 10.0, 10.0, 10.0);

        let mid_art = image_view(None);
        let mid_text = prose("", Style::Body, Ink::First, across - 40.0);
        mid_text.setAlignment(NSTextAlignment::Center);
        let mid = stack(true, 12.0, &[&mid_art, &mid_text]);
        mid.setAlignment(NSLayoutAttribute::CenterX);
        center(&mid, &view);
        middle(&mid, &view);
        mid.widthAnchor().constraintLessThanOrEqualToAnchor_constant(&view.widthAnchor(), -32.0).setActive(true);

        let text = plain(mtm());
        pin(&text, &view, 0.0, 0.0, 0.0, 0.0);
        let swatch = image_view(None);
        swatch.setImageScaling(NSImageScaling::ScaleAxesIndependently);
        swatch.setContentHuggingPriority_forOrientation(1.0, NSLayoutConstraintOrientation::Horizontal);
        swatch.setContentCompressionResistancePriority_forOrientation(1.0, NSLayoutConstraintOrientation::Horizontal);
        swatch.setContentCompressionResistancePriority_forOrientation(1.0, NSLayoutConstraintOrientation::Vertical);
        swatch.setContentHuggingPriority_forOrientation(1.0, NSLayoutConstraintOrientation::Vertical);
        top(&swatch, &text, 14.0);
        left(&swatch, &text, 14.0);
        right(&swatch, &text, 14.0);
        let swatch_tall = tall(&swatch, 120.0);
        let (scroll, reader) = kit::reader(picks, 10.0);
        if !picks {
            slim(&scroll);
        }
        text.addSubview(&scroll);
        under(&scroll, &swatch, 0.0);
        left(&scroll, &text, 0.0);
        right(&scroll, &text, 0.0);
        bottom(&scroll, &text, 0.0);
        for v in [&*picture as &NSView, &mid, &text] {
            v.setHidden(true);
        }
        PageView { view, picture, picture_at, caption, mid, mid_art, mid_text, text, swatch, swatch_tall, reader, shown: RefCell::new(None) }
    }

    pub fn show(&self, p: &Page) {
        if self.shown.borrow().as_ref() == Some(p) {
            return;
        }
        let words = styled(&p.text, p.center);
        let is_picture = matches!(p.art, Art::Picture(_));
        self.picture.setHidden(!is_picture);
        self.mid.setHidden(is_picture || !p.center);
        self.text.setHidden(is_picture || p.center);
        match &p.art {
            Art::Picture(id) => {
                self.picture_at.setImage(large(*id).as_deref());
                self.caption.setHidden(p.text.is_empty());
                self.caption.setAttributedStringValue(&words);
            }
            _ if p.center => {
                let (img, tint) = match &p.art {
                    Art::FileIcon(f) => (file_icon(f, 96.0), None),
                    Art::Symbol(n) => (Some(symbol_at(n, 38.0)), Some(ink(Ink::Third))),
                    _ => (None, None),
                };
                self.mid_art.setHidden(img.is_none());
                self.mid_art.setContentTintColor(tint.as_deref());
                self.mid_art.setImage(img.as_deref());
                self.mid_text.setAttributedStringValue(&words);
            }
            a => {
                let c = if let Art::Swatch(c) = a { Some(*c) } else { None };
                self.swatch.setHidden(c.is_none());
                self.swatch_tall.setConstant(if c.is_some() { 120.0 } else { 0.0 });
                self.swatch.setImage(c.map(|c| swatch(c, 300.0, 120.0, 10.0)).as_deref());
                show_text(&self.reader, &words);
                self.reader.setNeedsDisplay(true);
            }
        }
        *self.shown.borrow_mut() = Some(p.clone());
    }

    /// The page is on screen from now on, so a picture on it is worth reading at full size.
    pub fn seen(&self) {
        let id = self.shown.borrow().as_ref().and_then(|p| if let Art::Picture(id) = p.art { Some(id) } else { None });
        if let Some(id) = id {
            self.picture_came(id);
        }
    }

    /// The picture that was still being read is there now.
    pub fn picture_came(&self, id: ItemId) {
        if self.shown.borrow().as_ref().is_some_and(|p| p.art == Art::Picture(id)) {
            self.picture_at.setImage(large(id).as_deref());
        }
    }

    pub fn clear(&self) {
        *self.shown.borrow_mut() = None;
        self.picture_at.setImage(None);
        for v in [&*self.picture as &NSView, &self.mid, &self.text] {
            v.setHidden(true);
        }
    }
}

// ---- the note above an entry ----------------------------------------------------------------------------------------

/// The person's own words, on a soft background.
pub struct NoteBar {
    pub view: Retained<NSView>,
    words: Retained<NSTextField>,
}

impl NoteBar {
    pub fn new() -> NoteBar {
        let (view, _) = filled(8.0);
        let icon = image_view(Some(&symbol_at(sym::NOTE, 12.0)));
        icon.setContentTintColor(Some(&NSColor::controlAccentColor()));
        icon.setContentHuggingPriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
        let words = label("", Style::Callout, Ink::First);
        let row = stack(false, 7.0, &[&icon, &words]);
        pin(&row, &view, 7.0, 10.0, 7.0, 10.0);
        NoteBar { view, words }
    }
    pub fn show(&self, note: &str) {
        self.view.setHidden(note.is_empty());
        set_text(&self.words, note);
        self.words.setToolTip(Some(&s(note)));
    }
}
