//! The list that opens while ⌘V is held: Apple's own table, segmented control and text on the system's glass.
//! It never takes the keyboard from the app in front. Keys reach it through the engine.
use crate::app;
use crate::kit::{self, *};
use crate::panels::{self, Float};
use crate::rows::{self, NoteBar, PageView};
use crate::tap;
use crate::util::{guard, now, on_main_after};
use magpie_core::engine::{Click, Engine, Row};
use magpie_core::model::ItemId;
use magpie_core::ui::list::{self, Bottom, Choice, Head, Pane, Top};
use magpie_core::ui::page::{Ink, Page, Style};
use magpie_core::ui::sym;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::CATransaction;
use std::cell::{Cell, OnceCell, RefCell};
use std::time::{Duration, Instant};

pub const W: f64 = 860.0;
pub const H: f64 = 520.0;
const LIST: f64 = 430.0;
const ROW: f64 = 46.0;
const HINTS: usize = 13;

// The list is never the window being typed in, so its controls have to take the first click on them.
macro_rules! first_click {
    ($name:ident, $objc:literal, $($sup:ident),+) => {
        define_class!(
            #[unsafe(super($($sup),+))]
            #[thread_kind = MainThreadOnly]
            #[name = $objc]
            pub struct $name;

            unsafe impl NSObjectProtocol for $name {}

            impl $name {
                #[unsafe(method(acceptsFirstMouse:))]
                fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
                    true
                }
                #[unsafe(method(acceptsFirstResponder))]
                fn accepts_first_responder(&self) -> bool {
                    false
                }
            }
        );
        impl $name {
            fn make() -> Retained<Self> {
                let v = Self::alloc(mtm()).set_ivars(());
                let v: Retained<Self> = unsafe { msg_send![super(v), initWithFrame: area(60.0, 22.0)] };
                v.setTranslatesAutoresizingMaskIntoConstraints(false);
                v
            }
        }
    };
}
first_click!(Segments, "MagpieSegments", NSSegmentedControl, NSControl, NSView, NSResponder, NSObject);
first_click!(PopUp, "MagpiePopUp", NSPopUpButton, NSButton, NSControl, NSView, NSResponder, NSObject);
first_click!(Hint, "MagpieHint", NSButton, NSControl, NSView, NSResponder, NSObject);

struct Ui {
    float: Float,
    find: Retained<NSImageView>,
    head: Retained<NSTextField>,
    caret: Retained<NSTextInsertionIndicator>,
    count: Retained<NSTextField>,
    kinds: Retained<Segments>,
    filing: Retained<Segments>,
    collections: Retained<PopUp>,
    list: List,
    body: Retained<NSView>,
    blank: PageView,
    // The pane beside the list: an entry, or something to pick from.
    note: NoteBar,
    note_gap: Retained<NSLayoutConstraint>,
    page: PageView,
    app: Retained<NSImageView>,
    facts: Retained<NSTextField>,
    pick: Retained<NSView>,
    pick_icon: Retained<NSImageView>,
    pick_title: Retained<NSTextField>,
    choices: List,
    choices_tall: Retained<NSLayoutConstraint>,
    result: Retained<NSTextView>,
    hints: Vec<Retained<Hint>>,
    notice: Retained<NSTextField>,

    rows: RefCell<Vec<Row>>,
    /// What is searched for and what is marked. The rows show both, also while the list is closed.
    query: RefCell<String>,
    marks: RefCell<Vec<ItemId>>,
    options: RefCell<Vec<Choice>>,
    top: RefCell<Option<Top>>,
    pane: RefCell<Option<Pane>>,
    bottom: RefCell<Option<Bottom>>,
    up: Cell<bool>,
    /// Light or dark, as it was when everything was last drawn.
    look: RefCell<String>,
    /// How long the last few openings took, for the self-check.
    took: RefCell<Vec<Duration>>,
}

thread_local!(static UI: OnceCell<Ui> = const { OnceCell::new() });

fn ui<R>(f: impl FnOnce(&Ui) -> R) -> Option<R> {
    UI.with(|u| u.get().filter(|_| !BROKEN.with(|b| b.get())).map(f))
}
thread_local!(static BROKEN: Cell<bool> = const { Cell::new(false) });

/// macOS refused to draw the list. Left as it is, the next time macOS draws by itself it would end the app
/// over the same thing, so the list is emptied and not used again until Magpie starts afresh.
pub fn give_up() {
    ui(|u| {
        u.up.set(false);
        guard("hiding the list", || u.float.panel.orderOut(None));
        guard("emptying the list", || u.float.panel.setContentView(Some(&plain(mtm()))));
    });
    BROKEN.with(|b| b.set(true));
}

/// Whether there is a list to show. Without one, ⌘V is left to macOS.
pub fn is_built() -> bool {
    ui(|_| ()).is_some()
}

fn click(c: Click) {
    app::act(move |e, n| e.click(c, n));
}

pub fn build() {
    let float = Float::new(W, H, 24.0);
    float.panel.setTitle(&s("Magpie"));
    let h = float.holder.clone();

    // The top line: what is typed, and how many there are.
    let find = image_view(Some(&symbol_at(sym::FIND, 17.0)));
    find.setContentTintColor(Some(&ink(Ink::Second)));
    wide(&find, 22.0);
    let head = label("", Style::Title3, Ink::Third);
    head.setFont(Some(&NSFont::systemFontOfSize(18.0)));
    let caret = NSTextInsertionIndicator::initWithFrame(NSTextInsertionIndicator::alloc(mtm()), area(2.0, 22.0));
    caret.setHidden(true);
    wide(&caret, 2.0);
    tall(&caret, 22.0);
    let count = label("", Style::Callout, Ink::Second);
    count.setContentCompressionResistancePriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
    count.setContentHuggingPriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
    let line = plain(mtm());
    top(&line, &h, 0.0);
    left(&line, &h, 0.0);
    right(&line, &h, 0.0);
    tall(&line, 50.0);
    left(&find, &line, 18.0);
    middle(&find, &line);
    line.addSubview(&head);
    middle(&head, &line);
    after(&head, &find, 9.0);
    line.addSubview(&caret);
    middle(&caret, &line);
    after(&caret, &head, 1.0);
    right(&count, &line, 20.0);
    middle(&count, &line);
    clear_of(&count, &head, 14.0);
    // A click anywhere on the line starts a search, so this lies on top of it, unseen.
    let start = Hint::make();
    start.setTitle(&s(""));
    start.setTransparent(true);
    start.setAccessibilityLabel(Some(&s("Search")));
    on(&start, |_| click(Click::Search));
    pin(&start, &line, 0.0, 0.0, 0.0, 0.0);

    // The row of kinds, and the person's own collections.
    let kinds = Segments::make();
    kinds.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
    kinds.setAccessibilityLabel(Some(&s("Kinds")));
    on(&kinds, |_| {
        let k = ui(|u| u.top.borrow().as_ref().and_then(|t| t.kinds.get(u.kinds.selectedSegment().max(0) as usize).map(|k| k.kind))).flatten();
        if let Some(k) = k {
            click(Click::Kind(k));
        }
    });
    let filing = Segments::make();
    filing.setTrackingMode(NSSegmentSwitchTracking::Momentary);
    filing.setAccessibilityLabel(Some(&s("Put in a collection")));
    filing.setHidden(true);
    on(&filing, |_| {
        if let Some(n) = ui(|u| u.filing.selectedSegment()) {
            click(Click::Collection(n.max(0) as u8 + 2));
        }
    });
    let collections = PopUp::make();
    collections.setAccessibilityLabel(Some(&s("Collection")));
    collections.setHidden(true);
    on(&collections, |_| {
        if let Some(n) = ui(|u| u.collections.indexOfSelectedItem()) {
            click(Click::Collection(n.max(0) as u8 + 1));
        }
    });
    let bar = plain(mtm());
    h.addSubview(&bar);
    under(&bar, &line, 0.0);
    left(&bar, &h, 0.0);
    right(&bar, &h, 0.0);
    tall(&bar, 32.0);
    for v in [&*kinds as &NSView, &filing] {
        left(v, &bar, 16.0);
        middle(v, &bar);
        v.setContentHuggingPriority_forOrientation(800.0, NSLayoutConstraintOrientation::Horizontal);
    }
    right(&collections, &bar, 16.0);
    middle(&collections, &bar);

    // The hints at the bottom.
    let foot = plain(mtm());
    bottom(&foot, &h, 0.0);
    left(&foot, &h, 0.0);
    right(&foot, &h, 0.0);
    tall(&foot, 34.0);
    let r = rule(false);
    top(&r, &foot, 0.0);
    left(&r, &foot, 0.0);
    right(&r, &foot, 0.0);
    let hints: Vec<Retained<Hint>> = (0..HINTS)
        .map(|n| {
            let b = Hint::make();
            b.setBordered(false);
            b.setButtonType(NSButtonType::MomentaryChange);
            b.setTitle(&s(""));
            b.setHidden(true);
            on(&b, move |_| {
                let act = ui(|u| if let Some(Bottom::Hints(h)) = &*u.bottom.borrow() { h.get(n).and_then(|h| h.act) } else { None }).flatten();
                if let Some(a) = act {
                    click(Click::Key(a));
                }
            });
            b
        })
        .collect();
    let refs: Vec<&NSView> = hints.iter().map(|b| &***b as &NSView).collect();
    let row = stack(false, 14.0, &refs);
    left(&row, &foot, 18.0);
    middle(&row, &foot);
    let notice = label("", Style::Callout, Ink::First);
    left(&notice, &foot, 18.0);
    middle(&notice, &foot);
    notice.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&foot.trailingAnchor(), -18.0).setActive(true);

    // The list on the left, one entry on the right.
    let body = plain(mtm());
    h.addSubview(&body);
    under(&body, &bar, 6.0);
    left(&body, &h, 0.0);
    right(&body, &h, 0.0);
    foot.topAnchor().constraintEqualToAnchor(&body.bottomAnchor()).setActive(true);
    let list = {
        let mut rows = Rows::new(
            || ui(|u| u.rows.borrow().len()).unwrap_or(0),
            |t, i| {
                let l = ui(|u| u.line(i)).flatten()?;
                Some(rows::cell(t, &l))
            },
        );
        rows.lit = true;
        kit::list(NSTableViewStyle::Inset, Ways { press: Some(Box::new(|r| click(Click::Row(r)))), key: None, ..Default::default() }, rows)
    };
    list.table.setRowHeight(ROW);
    slim(&list.scroll);
    list.table.setAccessibilityLabel(Some(&s("Clipboard history")));
    top(&list.scroll, &body, 0.0);
    left(&list.scroll, &body, 0.0);
    bottom(&list.scroll, &body, 4.0);
    wide(&list.scroll, LIST);
    let r = rule(true);
    body.addSubview(&r);
    after(&r, &list.scroll, 2.0);
    top(&r, &body, 6.0);
    bottom(&r, &body, 8.0);

    let across = W - LIST - 8.0;
    let entry = plain(mtm());
    body.addSubview(&entry);
    after(&entry, &r, 0.0);
    top(&entry, &body, 0.0);
    bottom(&entry, &body, 0.0);
    right(&entry, &body, 0.0);
    let note = NoteBar::new();
    top(&note.view, &entry, 4.0);
    left(&note.view, &entry, 14.0);
    right(&note.view, &entry, 14.0);
    let page = PageView::new(false, across);
    let note_gap = {
        entry.addSubview(&page.view);
        let c = page.view.topAnchor().constraintEqualToAnchor_constant(&entry.topAnchor(), 0.0);
        c.setActive(true);
        c
    };
    left(&page.view, &entry, 4.0);
    right(&page.view, &entry, 4.0);
    let app = image_view(None);
    app.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    wide(&app, 16.0);
    tall(&app, 16.0);
    let facts = label("", Style::Small, Ink::Second);
    let about = stack(false, 6.0, &[&app, &facts]);
    left(&about, &entry, 16.0);
    bottom(&about, &entry, 9.0);
    tall(&about, 18.0);
    about.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&entry.trailingAnchor(), -14.0).setActive(true);
    about.topAnchor().constraintEqualToAnchor_constant(&page.view.bottomAnchor(), 6.0).setActive(true);

    let pick = plain(mtm());
    pin(&pick, &entry, 0.0, 0.0, 0.0, 0.0);
    let pick_icon = image_view(None);
    pick_icon.setContentTintColor(Some(&NSColor::controlAccentColor()));
    pick_icon.setContentHuggingPriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
    let pick_title = label("", Style::Headline, Ink::First);
    let t = stack(false, 7.0, &[&pick_icon, &pick_title]);
    top(&t, &pick, 8.0);
    left(&t, &pick, 16.0);
    tall(&t, 18.0);
    let choices = {
        let mut rows = Rows::new(
            || ui(|u| u.options.borrow().len()).unwrap_or(0),
            |t, i| {
                let c = ui(|u| u.options.borrow().get(i).cloned()).flatten()?;
                Some(choice(t, &c))
            },
        );
        rows.lit = true;
        rows.height = Some(Box::new(|i| ui(|u| tall_of(u.options.borrow().get(i))).unwrap_or(26.0)));
        kit::list(NSTableViewStyle::Inset, Ways { press: Some(Box::new(|r| click(Click::Sub(r)))), key: None, ..Default::default() }, rows)
    };
    slim(&choices.scroll);
    pick.addSubview(&choices.scroll);
    under(&choices.scroll, &t, 6.0);
    left(&choices.scroll, &pick, 0.0);
    right(&choices.scroll, &pick, 0.0);
    let choices_tall = tall(&choices.scroll, 100.0);
    let (rs, result) = reader(false, 8.0);
    slim(&rs);
    pick.addSubview(&rs);
    under(&rs, &choices.scroll, 4.0);
    left(&rs, &pick, 10.0);
    right(&rs, &pick, 10.0);
    // Gives way when the choices need the whole pane.
    let c = rs.bottomAnchor().constraintEqualToAnchor_constant(&pick.bottomAnchor(), -6.0);
    c.setPriority(700.0);
    c.setActive(true);
    pick.setHidden(true);

    let blank = PageView::new(false, W);
    h.addSubview(&blank.view);
    under(&blank.view, &bar, 0.0);
    left(&blank.view, &h, 0.0);
    right(&blank.view, &h, 0.0);
    foot.topAnchor().constraintEqualToAnchor(&blank.view.bottomAnchor()).setActive(true);
    blank.view.setHidden(true);

    UI.with(|c| {
        let _ = c.set(Ui {
            float,
            find,
            head,
            caret,
            count,
            kinds,
            filing,
            collections,
            list,
            body,
            blank,
            note,
            note_gap,
            page,
            app,
            facts,
            pick,
            pick_icon,
            pick_title,
            choices,
            choices_tall,
            result,
            hints,
            notice,
            rows: RefCell::default(),
            query: RefCell::default(),
            marks: RefCell::default(),
            options: RefCell::default(),
            top: RefCell::new(None),
            pane: RefCell::new(None),
            bottom: RefCell::new(None),
            up: Cell::new(false),
            look: RefCell::default(),
            took: RefCell::default(),
        });
    });
}

fn tall_of(c: Option<&Choice>) -> f64 {
    if c.is_some_and(|c| c.value.is_some()) { 40.0 } else { 26.0 }
}

/// One thing to pick: its number, its name, and the value under it when there is one.
fn choice(t: &NSTableView, c: &Choice) -> Retained<NSView> {
    // The number and both lines are told apart by where they stand in the cell.
    let name = if c.value.is_some() { "two" } else { "one" };
    let v: Retained<NSTableCellView> = reuse(t, name, || {
        let v = NSTableCellView::initWithFrame(NSTableCellView::alloc(mtm()), area(300.0, 26.0));
        let key = label("", Style::Small, Ink::Second);
        key.setAlignment(NSTextAlignment::Right);
        wide(&key, 14.0);
        left(&key, &v, 2.0);
        middle(&key, &v);
        let a = label("", if c.value.is_some() { Style::Small } else { Style::Body }, if c.value.is_some() { Ink::Second } else { Ink::First });
        let words = if c.value.is_some() {
            let b = label("", Style::Body, Ink::First);
            stack(true, 1.0, &[&a, &b])
        } else {
            stack(true, 0.0, &[&a])
        };
        v.addSubview(&words);
        middle(&words, &v);
        after(&words, &key, 10.0);
        right(&words, &v, 6.0);
        v
    });
    let subs = v.subviews();
    let text = |x: Option<Retained<NSView>>, t: &str| {
        if let Some(l) = x.and_then(|x| x.downcast::<NSTextField>().ok()) {
            set_text(&l, t);
        }
    };
    text(subs.iter().next(), &c.key.map_or(String::new(), |n| n.to_string()));
    if let Some(st) = subs.iter().nth(1).and_then(|x| x.downcast::<NSStackView>().ok()) {
        let l = st.arrangedSubviews();
        text(l.iter().next(), &c.label);
        if let Some(x) = &c.value {
            text(l.iter().nth(1), x);
        }
    }
    v.setAccessibilityLabel(Some(&s(&c.value.as_ref().map_or(c.label.clone(), |x| format!("{}, {x}", c.label)))));
    Retained::into_super(v)
}

// ---- bringing it up to date -------------------------------------------------------------------------------------

struct Now {
    rows: Vec<Row>,
    query: String,
    marks: Vec<ItemId>,
    sel: usize,
    top: Top,
    pane: Pane,
    bottom: Bottom,
    nothing: Option<Page>,
}

fn read(e: &Engine) -> Option<Now> {
    let ses = e.session.as_ref()?;
    Some(Now { rows: ses.rows.clone(), query: ses.query.clone(), marks: ses.marks.clone(), sel: ses.sel, top: list::top(e)?, pane: list::pane(e, now())?, bottom: list::bottom(e)?, nothing: list::nothing(e) })
}

impl Ui {
    /// What row `i` says.
    fn line(&self, i: usize) -> Option<list::Line> {
        let r = *self.rows.borrow().get(i)?;
        let (q, m) = (self.query.borrow(), self.marks.borrow());
        app::with(|e| list::line_for(e, &r, &q, &m, now())).flatten()
    }

    /// Everything is drawn anew when the Mac went from light to dark or back since the last time.
    fn check_look(&self) {
        let look = self.float.panel.effectiveAppearance().name().to_string();
        if *self.look.borrow() == look {
            return;
        }
        *self.look.borrow_mut() = look;
        self.rows.borrow_mut().clear();
        self.list.table.reloadData();
        self.options.borrow_mut().clear();
        self.choices.table.reloadData();
        *self.top.borrow_mut() = None;
        *self.pane.borrow_mut() = None;
        *self.bottom.borrow_mut() = None;
        self.page.clear();
        self.blank.clear();
    }

    fn show(&self, n: Now) {
        self.check_look();
        *self.query.borrow_mut() = n.query;
        *self.marks.borrow_mut() = n.marks;
        let same = *self.rows.borrow() == n.rows;
        if !same {
            *self.rows.borrow_mut() = n.rows;
            self.list.table.reloadData();
        }
        self.body.setHidden(n.nothing.is_some());
        self.blank.view.setHidden(n.nothing.is_none());
        match &n.nothing {
            Some(p) => self.blank.show(p),
            None => {
                self.list.select(Some(n.sel), true);
                if same {
                    // Only what is on screen, and of that only what changed.
                    for i in self.list.on_screen() {
                        if let (Some(l), Some(c)) = (self.line(i), self.list.cell::<rows::LineCell>(i)) {
                            c.show(&l);
                        }
                    }
                }
            }
        }
        if self.top.borrow().as_ref() != Some(&n.top) {
            self.show_top(&n.top);
            *self.top.borrow_mut() = Some(n.top);
        }
        if self.pane.borrow().as_ref() != Some(&n.pane) {
            self.show_pane(&n.pane);
            *self.pane.borrow_mut() = Some(n.pane);
        }
        if self.bottom.borrow().as_ref() != Some(&n.bottom) {
            self.show_bottom(&n.bottom);
            *self.bottom.borrow_mut() = Some(n.bottom);
        }
    }

    fn show_top(&self, t: &Top) {
        let old = self.top.borrow();
        let old = old.as_ref();
        set_text(&self.count, &t.count);
        if old.map(|o| &o.head) != Some(&t.head) {
            let (sign, words, typed, live) = match &t.head {
                Head::Rest(p) => (sym::FIND, p.as_str(), false, false),
                Head::Search { text, live } if text.is_empty() => (sym::FIND, "Type to search", false, *live),
                Head::Search { text, live } => (sym::FIND, text.as_str(), true, *live),
                Head::Note { text } if text.is_empty() => (sym::NOTE, "Your own words about this one, then Return", false, true),
                Head::Note { text } => (sym::NOTE, text.as_str(), true, true),
                Head::File(_) => (sym::FOLDER, "Put it in a collection", false, false),
            };
            self.find.setImage(Some(&symbol_at(sign, 17.0)));
            set_text(&self.head, words);
            self.head.setTextColor(Some(&ink(if typed { Ink::First } else { Ink::Third })));
            // The end of a long line is the part being typed.
            self.head.setLineBreakMode(if live && typed { NSLineBreakMode::ByTruncatingHead } else { NSLineBreakMode::ByTruncatingTail });
            self.caret.setHidden(!(live && typed));
            let file = if let Head::File(f) = &t.head { Some(f) } else { None };
            self.filing.setHidden(file.is_none());
            self.kinds.setHidden(file.is_some());
            if let Some(f) = file {
                self.filing.setSegmentCount(f.len() as NSInteger);
                for (i, (k, name)) in f.iter().enumerate() {
                    self.filing.setLabel_forSegment(&s(&format!("{k}  {}", short(name))), i as NSInteger);
                }
            }
        }
        if old.map(|o| (&o.kinds, o.kind)) != Some((&t.kinds, t.kind)) {
            let k = &self.kinds;
            if k.segmentCount() != t.kinds.len() as NSInteger {
                k.setSegmentCount(t.kinds.len() as NSInteger);
            }
            for (i, x) in t.kinds.iter().enumerate() {
                let n = i as NSInteger;
                k.setImage_forSegment(Some(&symbol(x.symbol, x.name)), n);
                k.setImageScaling_forSegment(NSImageScaling::ScaleProportionallyDown, n);
                k.setToolTip_forSegment(Some(&s(&format!("{}, {}", x.name, x.count))), n);
                k.setWidth_forSegment(0.0, n);
            }
            // Every name when there is room for them, otherwise only the chosen one's.
            for all in [true, false] {
                for (i, x) in t.kinds.iter().enumerate() {
                    let l = if i == t.kind { format!("{}  {}", x.name, x.count) } else if all { x.name.to_string() } else { String::new() };
                    k.setLabel_forSegment(&s(&l), i as NSInteger);
                }
                let room = W - 32.0 - if t.collections.is_empty() { 0.0 } else { 170.0 };
                if k.intrinsicContentSize().width <= room {
                    break;
                }
            }
            k.setSelectedSegment(t.kind as NSInteger);
        }
        if old.map(|o| (&o.collections, o.collection)) != Some((&t.collections, t.collection)) {
            let p = &self.collections;
            p.setHidden(t.collections.is_empty());
            p.removeAllItems();
            for (key, name) in &t.collections {
                // Added by hand, since the usual way drops a second item of the same name.
                if let Some(m) = p.menu() {
                    let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm()), &s(&short(name)), None, &s(&key.to_string())) };
                    i.setKeyEquivalentModifierMask(NSEventModifierFlags::empty());
                    m.addItem(&i);
                }
            }
            if t.collection < t.collections.len() {
                p.selectItemAtIndex(t.collection as NSInteger);
            }
        }
    }

    fn show_pane(&self, p: &Pane) {
        let picks = matches!(p, Pane::Pick { .. });
        self.pick.setHidden(!picks);
        for v in [&*self.page.view, &**self.facts] {
            v.setHidden(picks);
        }
        match p {
            Pane::Empty => self.page.clear(),
            Pane::Entry { page, note, facts, app, app_id } => {
                self.note.show(note);
                self.note_gap.setConstant(if note.is_empty() { 0.0 } else { 40.0 });
                self.page.show(page);
                let icon = app_icon(app_id, 16.0);
                self.app.setHidden(icon.is_none());
                self.app.setImage(icon.as_deref());
                set_text(&self.facts, &[app.as_str(), facts.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "));
            }
            Pane::Pick { symbol, title, list, sel, below } => {
                self.note.show("");
                self.app.setHidden(true);
                self.pick_icon.setImage(Some(&symbol_at(symbol, 13.0)));
                set_text(&self.pick_title, title);
                if *self.options.borrow() != *list {
                    *self.options.borrow_mut() = list.clone();
                    self.choices.table.reloadData();
                }
                let need = list.iter().map(|c| tall_of(Some(c))).sum::<f64>() + 12.0;
                let room = H - 50.0 - 32.0 - 34.0 - 6.0 - 32.0;
                self.choices_tall.setConstant(if below.is_empty() { need.min(room - 8.0) } else { need.min(room * 0.6) });
                self.choices.select(Some(*sel), true);
                show_text(&self.result, &styled(below, false));
            }
        }
    }

    fn show_bottom(&self, b: &Bottom) {
        let hints = match b {
            Bottom::Notice(n) => {
                set_text(&self.notice, n);
                &[][..]
            }
            Bottom::Hints(h) => &h[..],
        };
        self.notice.setHidden(!matches!(b, Bottom::Notice(_)));
        let (strong, soft) = (attrs(&NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightSemibold }), &ink(Ink::First), None), attrs(&NSFont::systemFontOfSize(12.0), &ink(Ink::Second), None));
        let mut left = W - 36.0;
        for (i, v) in self.hints.iter().enumerate() {
            let Some(h) = hints.get(i).filter(|_| left > 0.0) else {
                v.setHidden(true);
                continue;
            };
            let a = NSMutableAttributedString::new();
            a.appendAttributedString(&piece(&h.key, &strong));
            a.appendAttributedString(&piece(&format!(" {}", h.what), &soft));
            v.setAttributedTitle(&a);
            v.setAccessibilityLabel(Some(&s(&format!("{}, key {}", h.what, h.key))));
            // As many as fit, so none is cut in half.
            left -= v.intrinsicContentSize().width;
            v.setHidden(left < 0.0);
            left -= 14.0;
        }
    }
}

/// A collection's name, short enough for a button.
fn short(name: &str) -> String {
    if name.chars().count() > 16 { format!("{}…", name.chars().take(15).collect::<String>().trim_end()) } else { name.to_string() }
}

// ---- opening and closing ------------------------------------------------------------------------------------------

pub fn redraw() {
    if !ui(|u| u.up.get()).unwrap_or(false) {
        return;
    }
    if let Some(n) = app::with(|e| read(e)).flatten() {
        ui(|u| u.show(n));
    }
}

/// Fills the list in while it is still out of sight, from the moment ⌘V goes down. Then showing it is only a
/// matter of bringing it to the front.
pub fn prepare() {
    if ui(|u| u.up.get()).unwrap_or(true) {
        return;
    }
    if let Some(n) = app::with(|e| read(e)).flatten() {
        ui(|u| {
            rows::lightly(|| u.show(n));
            u.float.panel.layoutIfNeeded();
        });
    }
}

pub fn open() {
    let start = Instant::now();
    let own_keys = !tap::is_on();
    ui(|u| {
        u.up.set(true);
        u.float.panel.takes_keys(own_keys);
        u.float.place(W, H, 0.56);
    });
    redraw();
    ui(|u| {
        u.float.panel.layoutIfNeeded();
        u.float.arrive();
        if own_keys {
            u.float.panel.makeKeyWindow();
        }
        CATransaction::flush();
        u.page.seen();
        let mut t = u.took.borrow_mut();
        if t.len() >= 30 {
            t.remove(0);
        }
        t.push(start.elapsed());
    });
}

pub fn close() {
    ui(|u| {
        u.up.set(false);
        if let Some(m) = u.collections.menu() {
            m.cancelTrackingWithoutAnimation();
        }
        u.float.panel.orderOut(None);
    });
    panels::close_look();
    // A moment later, since the list is often opened again right away. Then nothing large stays in memory.
    let turn = CLOSED.with(|c| c.replace(c.get() + 1) + 1);
    on_main_after(20_000, move || {
        if CLOSED.with(|c| c.get()) == turn && !ui(|u| u.up.get()).unwrap_or(true) {
            ui(|u| {
                *u.pane.borrow_mut() = None;
                u.page.clear();
            });
            rows::forget_large();
        }
    });
}

thread_local!(static CLOSED: Cell<u64> = const { Cell::new(0) });

/// Lays the list out once where nobody sees it, so the first opening finds everything ready.
pub fn warm() {
    if ui(|u| u.up.get()).unwrap_or(true) {
        return;
    }
    let Some(n) = app::with(|e| e.peek(now(), 0, read)).flatten().flatten() else { return };
    ui(|u| {
        u.show(n);
        let p = &u.float.panel;
        p.setAlphaValue(0.0);
        p.setIgnoresMouseEvents(true);
        p.orderFrontRegardless();
        p.displayIfNeeded();
        CATransaction::flush();
        p.orderOut(None);
        p.setIgnoresMouseEvents(false);
        p.setAlphaValue(1.0);
    });
}

pub fn picture_came(id: ItemId) {
    ui(|u| {
        if u.up.get() {
            u.page.picture_came(id);
        }
    });
}

pub fn dress_again() {
    ui(|u| u.float.dress());
}

/// How long the list took to come up lately: the usual, the slowest, and how many times.
pub fn open_times() -> Option<(Duration, Duration, usize)> {
    ui(|u| {
        let mut t = u.took.borrow().clone();
        t.sort();
        Some((*t.get(t.len() / 2)?, *t.last()?, t.len()))
    })
    .flatten()
}

/// The panel and its back, for the report and for saving a picture.
pub fn panel() -> Option<(Retained<NSWindow>, Back)> {
    ui(|u| (Retained::into_super(Retained::into_super(u.float.panel.clone())), u.float.back()))
}

/// How long it takes to bring the list to its next row and lay it out, in milliseconds.
pub fn step_time(rows: usize) -> Option<f64> {
    let steps = rows.min(12);
    if steps < 2 || ui(|u| u.up.get()).unwrap_or(true) {
        return None;
    }
    let mut all = vec![];
    for i in 0..steps {
        let n = app::with(|e| e.peek(now(), i, read)).flatten().flatten()?;
        let t = Instant::now();
        ui(|u| {
            u.show(n);
            u.float.panel.layoutIfNeeded();
        });
        all.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    all.sort_by(f64::total_cmp);
    ui(|u| {
        *u.pane.borrow_mut() = None;
        u.page.clear();
    });
    all.get(all.len() / 2).copied()
}
