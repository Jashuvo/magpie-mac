//! Magpie's main window: a sidebar of kinds and collections, the history, and the chosen entry beside it.
//! A normal Mac window, with a toolbar, a search field, menus and keys that work as in other apps.
use crate::app::{self, Delegate};
use crate::grid::{self, Grid};
use crate::kit::{self, *};
use crate::panels;
use crate::rows::{self, NoteBar, PageView};
use crate::util::{guard, now};
use crate::{clip, dialogs};
use magpie_core::engine::{key, Fx};
use magpie_core::model::*;
use magpie_core::ui::list::Line;
use magpie_core::ui::page::{facts, title, Ink, Page, Style};
use magpie_core::ui::sym;
use magpie_core::ui::window::*;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, OnceCell, RefCell};

const COPY: &str = "copy";
const OPEN: &str = "open";
const LOOK: &str = "look";
const PIN: &str = "pin";
const NOTE: &str = "note";
const FILE: &str = "file";
const DELETE: &str = "delete";
const SEARCH: &str = "search";
/// What is dragged from the history to a collection.
const DRAG: &str = "app.magpie.item";

struct Win {
    win: Retained<NSWindow>,
    side: List,
    list: List,
    grid: Grid,
    blank: PageView,
    detail: Detail,
    find: RefCell<Option<Retained<NSSearchToolbarItem>>>,
    _bar: Retained<Bar>,
    place: RefCell<Place>,
    nodes: RefCell<Vec<Node>>,
    entries: RefCell<Vec<Entry>>,
    /// Set while the window itself changes what is chosen, so that is not taken for a click.
    quiet: Cell<bool>,
}

struct Detail {
    head: Retained<NSView>,
    icon: Retained<NSImageView>,
    name: Retained<NSTextField>,
    facts: Retained<NSTextField>,
    note: NoteBar,
    stage: Retained<NSView>,
    stage_top: Retained<NSLayoutConstraint>,
    blank: PageView,
    shown: RefCell<Option<(ItemId, u64)>>,
}

thread_local!(static WIN: OnceCell<Win> = const { OnceCell::new() });

fn win<R>(f: impl FnOnce(&Win) -> R) -> Option<R> {
    WIN.with(|w| w.get().map(f))
}

// ---- the toolbar -----------------------------------------------------------------------------------------------

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieBar"]
    struct Bar;

    unsafe impl NSObjectProtocol for Bar {}

    unsafe impl NSToolbarDelegate for Bar {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn item_for(&self, _t: &NSToolbar, id: &NSToolbarItemIdentifier, _will: bool) -> Option<Retained<NSToolbarItem>> {
            guard("toolbar", || tool(&id.to_string())).flatten()
        }
        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn usual(&self, _t: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            usual_tools()
        }
        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed(&self, _t: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            usual_tools()
        }
    }
);

fn usual_tools() -> Retained<NSArray<NSToolbarItemIdentifier>> {
    let own: Vec<Retained<NSString>> = [COPY, OPEN, LOOK, PIN, NOTE, FILE, DELETE, SEARCH].iter().map(|n| s(n)).collect();
    unsafe {
        NSArray::from_slice(&[
            NSToolbarToggleSidebarItemIdentifier,
            NSToolbarSidebarTrackingSeparatorItemIdentifier,
            NSToolbarFlexibleSpaceItemIdentifier,
            &*own[0],
            &*own[1],
            &*own[2],
            NSToolbarSpaceItemIdentifier,
            &*own[3],
            &*own[4],
            &*own[5],
            NSToolbarSpaceItemIdentifier,
            &*own[6],
            &*own[7],
        ])
    }
}

fn tool(id: &str) -> Option<Retained<NSToolbarItem>> {
    let m = mtm();
    if id == SEARCH {
        let i = NSSearchToolbarItem::initWithItemIdentifier(NSSearchToolbarItem::alloc(m), &s(id));
        let f = i.searchField();
        f.setPlaceholderString(Some(&s("Search")));
        app::with_delegate(|d| unsafe {
            f.setDelegate(Some(ProtocolObject::from_ref(d)));
            f.setTarget(Some(d));
            f.setAction(Some(sel!(searched:)));
        });
        f.setSendsSearchStringImmediately(true);
        FIND.with(|x| *x.borrow_mut() = Some(i.clone()));
        return Some(Retained::into_super(i));
    }
    let (symbol_name, words, tip, act): (&str, &str, &str, Sel) = match id {
        COPY => (sym::COPY, "Copy", "Copy this item, to paste it with ⌘V", sel!(copyItem:)),
        OPEN => (sym::OPEN, "Open", "Open the link, or show the file in Finder", sel!(openItem:)),
        LOOK => (sym::LOOK, "Float", "Keep it on screen above other apps", sel!(floatItem:)),
        PIN => (sym::PIN_OPEN, "Pin", "Keep it at the top, or let it go", sel!(pinItem:)),
        NOTE => (sym::NOTE, "Note", "Write a note on this item", sel!(noteItem:)),
        DELETE => (sym::DELETE, "Delete", "Remove it from the history", sel!(deleteItem:)),
        FILE => {
            let i = NSMenuToolbarItem::initWithItemIdentifier(NSMenuToolbarItem::alloc(m), &s(id));
            i.setImage(Some(&symbol(sym::FOLDER, "Collection")));
            i.setLabel(&s("Collection"));
            i.setToolTip(Some(&s("Put it in a collection")));
            let menu = NSMenu::new(m);
            menu.setAutoenablesItems(false);
            let f = filler(fill_collections);
            menu.setDelegate(Some(ProtocolObject::from_ref(&*f)));
            FILLERS.with(|x| x.borrow_mut().push(f));
            i.setMenu(&menu);
            i.setShowsIndicator(true);
            i.setBordered(true);
            return Some(Retained::into_super(i));
        }
        _ => return None,
    };
    let i = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(m), &s(id));
    i.setImage(Some(&symbol(symbol_name, words)));
    i.setLabel(&s(words));
    i.setPaletteLabel(&s(words));
    i.setToolTip(Some(&s(tip)));
    i.setBordered(true);
    app::with_delegate(|d| unsafe {
        i.setTarget(Some(d));
        i.setAction(Some(act));
    });
    Some(i)
}

thread_local! {
    // The toolbar makes its items while the window is still being put together.
    static FIND: RefCell<Option<Retained<NSSearchToolbarItem>>> = const { RefCell::new(None) };
    static FILLERS: RefCell<Vec<Retained<Filler>>> = const { RefCell::new(vec![]) };
}

// ---- menus that are made when they open ---------------------------------------------------------------------------

type Fill = Box<dyn Fn(&NSMenu)>;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieFiller"]
    #[ivars = Fill]
    pub struct Filler;

    unsafe impl NSObjectProtocol for Filler {}

    unsafe impl NSMenuDelegate for Filler {
        #[unsafe(method(menuNeedsUpdate:))]
        fn needs_update(&self, m: &NSMenu) {
            guard("menu", || {
                m.removeAllItems();
                (self.ivars())(m)
            });
        }
    }
);

pub fn filler(f: impl Fn(&NSMenu) + 'static) -> Retained<Filler> {
    let this = Filler::alloc(mtm()).set_ivars(Box::new(f) as Fill);
    unsafe { msg_send![super(this), init] }
}

/// The person's collections, with a tick beside those the chosen entries are in.
fn fill_collections(m: &NSMenu) {
    let ids = chosen();
    let (names, filed) = app::with(|e| {
        let f: Vec<u16> = ids.iter().filter_map(|i| e.lib.get(*i)).map(|i| i.filed).collect();
        (e.lib.index.collections.clone(), f)
    })
    .unwrap_or_default();
    for (i, n) in names.iter().enumerate() {
        let c = i as u8 + 1;
        let on = !filed.is_empty() && filed.iter().all(|f| f & (1 << c) != 0);
        let ids = ids.clone();
        let it = menu_item(m, n, move || put_in(&ids, c, !on));
        it.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        it.setEnabled(!filed.is_empty());
    }
    if !names.is_empty() {
        m.addItem(&NSMenuItem::separatorItem(mtm()));
    }
    let ids = ids.clone();
    menu_item(m, "New Collection…", move || {
        if let Some(c) = dialogs::new_collection() {
            put_in(&ids, c, true);
        }
    });
}

fn put_in(ids: &[ItemId], c: u8, on: bool) {
    let ids = ids.to_vec();
    app::act(move |e, _| {
        for id in ids {
            let is = e.lib.get(id).is_some_and(|i| i.filed & (1 << c) != 0);
            if is != on {
                e.lib.toggle_filed(id, c);
            }
        }
        vec![Fx::Save]
    });
}

fn fill_entry_menu(m: &NSMenu) {
    take_clicked();
    let ids = chosen();
    let its: Vec<Item> = app::with(|e| ids.iter().filter_map(|i| e.lib.get(*i)).cloned().collect()).unwrap_or_default();
    let Some(first) = its.first() else { return };
    let many = its.len() > 1;
    menu_item(m, if many { "Copy Together" } else { "Copy" }, copy);
    if !many && opens(first) {
        menu_item(m, if first.kind == Kind::Files { "Show in Finder" } else if first.kind == Kind::Email { "Write an Email" } else { "Open Link" }, open_chosen);
    }
    if !many {
        menu_item(m, "Keep on Screen", float);
    }
    m.addItem(&NSMenuItem::separatorItem(mtm()));
    menu_item(m, if its.iter().all(|i| i.pinned) { "Unpin" } else { "Pin" }, pin_chosen);
    if !many {
        menu_item(m, if first.note.is_empty() { "Add Note…" } else { "Edit Note…" }, note);
    }
    let sub = NSMenu::new(mtm());
    sub.setAutoenablesItems(false);
    fill_collections(&sub);
    let top = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm()), &s("Add to Collection"), None, &s("")) };
    top.setSubmenu(Some(&sub));
    m.addItem(&top);
    m.addItem(&NSMenuItem::separatorItem(mtm()));
    menu_item(m, "Delete", delete);
}

fn fill_side_menu(m: &NSMenu) {
    let n = win(|w| {
        let r = w.side.table.clickedRow();
        if r >= 0 { w.nodes.borrow().get(r as usize).cloned() } else { None }
    })
    .flatten();
    if let Some(Node::Collection(c, name, _)) = n {
        let old = name.clone();
        menu_item(m, "Rename…", move || dialogs::rename_collection(c, &old));
        menu_item(m, "Delete Collection…", move || dialogs::delete_collection(c, &name));
        m.addItem(&NSMenuItem::separatorItem(mtm()));
    }
    menu_item(m, "New Collection…", || {
        dialogs::new_collection();
    });
}

// ---- building it -----------------------------------------------------------------------------------------------------

fn controller(v: &NSView) -> Retained<NSViewController> {
    let c = NSViewController::new(mtm());
    c.setView(v);
    c
}

fn pane(across: f64) -> Retained<NSView> {
    let v = plain(mtm());
    // The split view decides the size of these. Until then they need room for what is in them.
    v.setFrame(area(across, 640.0));
    v.setTranslatesAutoresizingMaskIntoConstraints(true);
    v
}

fn build(d: &Delegate) -> Win {
    let m = mtm();

    // The sidebar.
    let side = {
        let mut r = Rows::new(|| win(|w| w.nodes.borrow().len()).unwrap_or(0), |t, i| side_row(t, &win(|w| w.nodes.borrow().get(i).cloned()).flatten()?));
        r.head = Some(Box::new(|i| win(|w| matches!(w.nodes.borrow().get(i), Some(Node::Head(_)))).unwrap_or(false)));
        r.grouped = true;
        r.picked = Some(Box::new(side_picked));
        r.drop = Some(Box::new(|row, board| {
            let Some(Node::Collection(c, ..)) = win(|w| w.nodes.borrow().get(row).cloned()).flatten() else { return false };
            if let Some(b) = board {
                let ids: Vec<ItemId> = b.pasteboardItems().map(|v| v.iter().filter_map(|i| i.stringForType(&s(DRAG))?.to_string().parse().ok()).collect()).unwrap_or_default();
                put_in(&ids, c, true);
            }
            true
        }));
        kit::list(NSTableViewStyle::SourceList, Ways::default(), r)
    };
    // Row height and text follow the sidebar size chosen in System Settings.
    side.table.setRowSizeStyle(NSTableViewRowSizeStyle::Default);
    side.table.setAllowsEmptySelection(false);
    side.table.setAccessibilityLabel(Some(&s("Kinds and collections")));
    side.table.registerForDraggedTypes(&NSArray::from_retained_slice(&[s(DRAG)]));
    let add = button("New Collection", || {
        dialogs::new_collection();
    });
    add.setBordered(false);
    add.setImage(Some(&symbol(sym::ADD, "")));
    add.setImagePosition(NSCellImagePosition::ImageLeading);
    add.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    let sv = pane(216.0);
    top(&side.scroll, &sv, 0.0);
    kit::left(&side.scroll, &sv, 0.0);
    kit::right(&side.scroll, &sv, 0.0);
    kit::left(&add, &sv, 14.0);
    bottom(&add, &sv, 12.0);
    under(&add, &side.scroll, 8.0);

    // The history itself, as rows or as pictures.
    let list = {
        let mut r = Rows::new(
            || win(|w| w.entries.borrow().len()).unwrap_or(0),
            |t, i| {
                let (e, p) = win(|w| Some((*w.entries.borrow().get(i)?, w.place.borrow().clone()))).flatten()?;
                match e {
                    Entry::Day(d) => Some(day_row(t, d)),
                    Entry::Item(id) => Some(rows::cell(t, &line_of(id, &p)?)),
                }
            },
        );
        r.head = Some(Box::new(|i| win(|w| matches!(w.entries.borrow().get(i), Some(Entry::Day(_)))).unwrap_or(false)));
        r.height = Some(Box::new(|i| if win(|w| matches!(w.entries.borrow().get(i), Some(Entry::Day(_)))).unwrap_or(false) { 28.0 } else { 48.0 }));
        r.picked = Some(Box::new(|| {
            if win(|w| !w.quiet.get()).unwrap_or(false) {
                chosen_changed();
            }
        }));
        r.drag = Some(Box::new(|i| {
            let Some(Entry::Item(id)) = win(|w| w.entries.borrow().get(i).copied()).flatten() else { return None };
            dragged(id)
        }));
        kit::list(NSTableViewStyle::Inset, Ways { press: None, key: Some(Box::new(pressed)), ..Default::default() }, r)
    };
    list.table.setBackgroundColor(&NSColor::controlBackgroundColor());
    list.scroll.setBackgroundColor(&NSColor::controlBackgroundColor());
    list.scroll.setDrawsBackground(true);
    list.table.setAllowsMultipleSelection(true);
    list.table.setAccessibilityLabel(Some(&s("History")));
    unsafe { list.table.setDoubleAction(Some(sel!(copyItem:))) };
    unsafe { list.table.setTarget(Some(d)) };
    let grid = Grid::new(
        || {
            if win(|w| !w.quiet.get()).unwrap_or(false) {
                chosen_changed();
            }
        },
        copy,
        pressed,
    );
    let menu = NSMenu::new(m);
    menu.setAutoenablesItems(false);
    let f = filler(fill_entry_menu);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*f)));
    unsafe { list.table.setMenu(Some(&menu)) };
    let grid_menu = NSMenu::new(m);
    grid_menu.setAutoenablesItems(false);
    grid_menu.setDelegate(Some(ProtocolObject::from_ref(&*f)));
    grid.set_menu(&grid_menu);
    let side_menu = NSMenu::new(m);
    side_menu.setAutoenablesItems(false);
    let g = filler(fill_side_menu);
    side_menu.setDelegate(Some(ProtocolObject::from_ref(&*g)));
    unsafe { side.table.setMenu(Some(&side_menu)) };
    FILLERS.with(|x| x.borrow_mut().extend([f, g]));
    let lv = pane(368.0);
    for v in [&list.scroll, &grid.scroll] {
        pin(v, &lv, 0.0, 0.0, 0.0, 0.0);
    }
    let blank = PageView::new(false, 300.0);
    pin(&blank.view, &lv, 40.0, 0.0, 0.0, 0.0);

    // The chosen entry.
    let dv = pane(436.0);
    let detail = {
        let head = plain(m);
        let icon = image_view(None);
        wide(&icon, 32.0);
        tall(&icon, 32.0);
        let name = label("", Style::Headline, Ink::First);
        let facts = label("", Style::Small, Ink::Second);
        let words = stack(true, 2.0, &[&name, &facts]);
        kit::left(&icon, &head, 18.0);
        middle(&icon, &head);
        head.addSubview(&words);
        after(&words, &icon, 10.0);
        middle(&words, &head);
        kit::right(&words, &head, 18.0);
        tall(&head, 52.0);
        dv.addSubview(&head);
        head.topAnchor().constraintEqualToAnchor(&dv.safeAreaLayoutGuide().topAnchor()).setActive(true);
        kit::left(&head, &dv, 0.0);
        kit::right(&head, &dv, 0.0);
        let note = NoteBar::new();
        dv.addSubview(&note.view);
        under(&note.view, &head, 0.0);
        kit::left(&note.view, &dv, 16.0);
        kit::right(&note.view, &dv, 16.0);
        let stage = plain(m);
        dv.addSubview(&stage);
        let stage_top = stage.topAnchor().constraintEqualToAnchor_constant(&head.bottomAnchor(), 0.0);
        stage_top.setActive(true);
        kit::left(&stage, &dv, 8.0);
        kit::right(&stage, &dv, 8.0);
        bottom(&stage, &dv, 8.0);
        let blank = PageView::new(false, 300.0);
        pin(&blank.view, &dv, 40.0, 0.0, 0.0, 0.0);
        Detail { head, icon, name, facts, note, stage, stage_top, blank, shown: RefCell::new(None) }
    };

    // Side by side.
    let split = NSSplitViewController::new(m);
    let a = NSSplitViewItem::sidebarWithViewController(&controller(&sv));
    a.setMinimumThickness(180.0);
    a.setMaximumThickness(300.0);
    let b = NSSplitViewItem::contentListWithViewController(&controller(&lv));
    b.setMinimumThickness(300.0);
    b.setHoldingPriority(255.0);
    let c = NSSplitViewItem::splitViewItemWithViewController(&controller(&dv));
    c.setMinimumThickness(280.0);
    for i in [&a, &b, &c] {
        split.addSplitViewItem(i);
    }
    let sp = split.splitView();
    sp.setAutosaveName(Some(&s("Magpie.split")));

    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable | NSWindowStyleMask::FullSizeContentView;
    let w = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(m), area(1020.0, 640.0), style, NSBackingStoreType::Buffered, false) };
    unsafe { w.setReleasedWhenClosed(false) };
    w.setTitle(&s("Magpie"));
    w.setIdentifier(Some(&s("history")));
    w.setContentViewController(Some(&split));
    w.setContentSize(size(1020.0, 640.0));
    w.setContentMinSize(size(800.0, 440.0));
    w.setTabbingMode(NSWindowTabbingMode::Disallowed);
    w.setAutorecalculatesKeyViewLoop(true);
    let bar: Retained<Bar> = unsafe { msg_send![super(Bar::alloc(m).set_ivars(())), init] };
    let t = NSToolbar::initWithIdentifier(NSToolbar::alloc(m), &s("Magpie.history"));
    t.setDelegate(Some(ProtocolObject::from_ref(&*bar)));
    t.setDisplayMode(NSToolbarDisplayMode::IconOnly);
    t.setAllowsUserCustomization(false);
    w.setToolbar(Some(&t));
    w.setToolbarStyle(NSWindowToolbarStyle::Unified);
    w.setDelegate(Some(ProtocolObject::from_ref(d)));
    w.center();
    w.setFrameAutosaveName(&s("Magpie.history"));
    Win {
        win: w,
        side,
        list,
        grid,
        blank,
        detail,
        find: RefCell::new(FIND.with(|f| f.borrow_mut().take())),
        _bar: bar,
        place: RefCell::new(Place { zone: zone(), ..Default::default() }),
        nodes: RefCell::default(),
        entries: RefCell::default(),
        quiet: Cell::new(false),
    }
}

fn zone() -> i64 {
    NSTimeZone::localTimeZone().secondsFromGMT() as i64 * 1000
}

fn side_row(t: &NSTableView, n: &Node) -> Option<Retained<NSView>> {
    if let Node::Head(name) = n {
        let v: Retained<NSTableCellView> = reuse(t, "head", || {
            let v = NSTableCellView::initWithFrame(NSTableCellView::alloc(mtm()), area(200.0, 20.0));
            // macOS gives headings in a sidebar their size and colour through this field.
            let l = NSTextField::labelWithString(&s(""), mtm());
            l.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            // A heading's row runs the whole width, the rows under it start a little further in.
            kit::left(&l, &v, 18.0);
            kit::right(&l, &v, 10.0);
            middle(&l, &v);
            unsafe { v.setTextField(Some(&l)) };
            v
        });
        if let Some(l) = unsafe { v.textField() } {
            set_text(&l, name);
        }
        return Some(Retained::into_super(v));
    }
    let (symbol_name, name, n) = match n {
        Node::Kind(k, n) => (sym::shelf(*k), k.map_or("Everything", |k| k.name()).to_string(), *n),
        Node::Collection(_, c, n) => (sym::FOLDER, c.clone(), *n),
        Node::Head(_) => return None,
    };
    let v: Retained<NSTableCellView> = reuse(t, "side", || {
        let v = NSTableCellView::initWithFrame(NSTableCellView::alloc(mtm()), area(200.0, 24.0));
        let i = image_view(None);
        let l = NSTextField::labelWithString(&s(""), mtm());
        l.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        l.setContentCompressionResistancePriority_forOrientation(240.0, NSLayoutConstraintOrientation::Horizontal);
        let c = label("", Style::Callout, Ink::Second);
        c.setContentCompressionResistancePriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
        c.setContentHuggingPriority_forOrientation(900.0, NSLayoutConstraintOrientation::Horizontal);
        wide(&i, 20.0);
        kit::left(&i, &v, 2.0);
        middle(&i, &v);
        v.addSubview(&l);
        after(&l, &i, 6.0);
        middle(&l, &v);
        kit::right(&c, &v, 4.0);
        middle(&c, &v);
        clear_of(&c, &l, 6.0);
        unsafe {
            v.setTextField(Some(&l));
            v.setImageView(Some(&i));
        }
        v
    });
    if let Some(l) = unsafe { v.textField() } {
        set_text(&l, &name);
    }
    if let Some(i) = unsafe { v.imageView() } {
        i.setImage(Some(&symbol(symbol_name, "")));
    }
    if let Some(c) = v.subviews().lastObject().and_then(|c| c.downcast::<NSTextField>().ok()) {
        set_text(&c, &n.to_string());
    }
    v.setAccessibilityLabel(Some(&s(&format!("{name}, {n}"))));
    Some(Retained::into_super(v))
}

fn day_row(t: &NSTableView, d: &str) -> Retained<NSView> {
    let v: Retained<NSTableCellView> = reuse(t, "day", || {
        let v = NSTableCellView::initWithFrame(NSTableCellView::alloc(mtm()), area(200.0, 28.0));
        let l = label("", Style::Small, Ink::Second);
        l.setFont(Some(&NSFont::systemFontOfSize_weight(NSFont::smallSystemFontSize(), unsafe { NSFontWeightSemibold })));
        kit::left(&l, &v, 6.0);
        kit::right(&l, &v, 4.0);
        bottom(&l, &v, 4.0);
        unsafe { v.setTextField(Some(&l)) };
        v
    });
    if let Some(l) = unsafe { v.textField() } {
        set_text(&l, d);
    }
    Retained::into_super(v)
}

fn line_of(id: ItemId, p: &Place) -> Option<Line> {
    app::with(|e| history_row(&e.lib, id, p, now())).flatten()
}

/// What a row carries when it is dragged: its number for a collection here, and its text or file for other apps.
fn dragged(id: ItemId) -> Option<Retained<ProtocolObject<dyn NSPasteboardWriting>>> {
    let it = app::with(|e| e.lib.get(id).cloned()).flatten()?;
    let i = NSPasteboardItem::new();
    i.setString_forType(&s(&id.to_string()), &s(DRAG));
    match it.kind {
        Kind::Files => {
            if let [f] = &it.files[..] {
                i.setString_forType(&s(&clip::file_url(f)), &s(uti::FILE_URL));
            }
        }
        k if k.is_textual() => {
            let t = app::store().map(|st| magpie_core::library::full_text(&it, &st)).unwrap_or_else(|| it.text.clone());
            i.setString_forType(&s(&t), &s(uti::TEXT));
        }
        _ => {}
    }
    Some(ProtocolObject::from_retained(i))
}

// ---- showing it ----------------------------------------------------------------------------------------------------------

/// Builds the window if there is none yet, without showing it.
pub fn ready() -> bool {
    if win(|_| ()).is_none() {
        let mut made = None;
        app::with_delegate(|d| made = Some(build(d)));
        if let Some(w) = made {
            WIN.with(|c| {
                let _ = c.set(w);
            });
        }
    }
    win(|_| ()).is_some()
}

pub fn open() {
    ready();
    let new = win(|w| !w.win.isVisible()).unwrap_or(false);
    refresh_all();
    if new && win(|w| w.shown_ids().is_empty()).unwrap_or(false) {
        choose_first();
    }
    win(|w| {
        app::bring_forward(&w.win);
        if new {
            w.focus();
        }
    });
}

pub fn is_open() -> bool {
    win(|w| w.win.isVisible() || w.win.isMiniaturized()).unwrap_or(false)
}
pub fn window() -> Option<Retained<NSWindow>> {
    win(|w| w.win.clone())
}

/// The history changed: bring the window up to date if anyone can see it.
pub fn refresh() {
    if is_open() {
        refresh_all();
    }
}

impl Win {
    fn focus(&self) {
        let v: &NSView = if self.list.scroll.isHidden() { self.grid.view() } else { &self.list.table };
        self.win.makeFirstResponder(Some(v));
    }
    fn shown_ids(&self) -> Vec<ItemId> {
        if self.entries.borrow().is_empty() {
            return vec![];
        }
        if self.list.scroll.isHidden() {
            return self.grid.chosen();
        }
        let e = self.entries.borrow();
        let mut out = vec![];
        let set = self.list.table.selectedRowIndexes();
        let mut i = set.firstIndex();
        while i != NSNotFound as usize {
            if let Some(Entry::Item(id)) = e.get(i) {
                out.push(*id);
            }
            i = set.indexGreaterThanIndex(i);
        }
        out
    }
    fn select(&self, ids: &[ItemId]) {
        let set = NSMutableIndexSet::new();
        for (i, e) in self.entries.borrow().iter().enumerate() {
            if matches!(e, Entry::Item(id) if ids.contains(id)) {
                set.addIndex(i);
            }
        }
        self.list.table.selectRowIndexes_byExtendingSelection(&set, false);
    }
}

fn refresh_all() {
    let Some((p, before)) = win(|w| (w.place.borrow().clone(), w.shown_ids())) else { return };
    let Some((nodes, entries, head)) = app::with(|e| {
        // A collection can be gone, or a kind can have nothing left in it.
        let list = entries(&e.lib, &p, now());
        let n = list.iter().filter(|e| matches!(e, Entry::Item(_))).count();
        (sidebar(&e.lib), list, heading(&e.lib, &p, n))
    }) else {
        return;
    };
    let grid = is_grid(&p);
    win(|w| {
        w.quiet.set(true);
        if *w.nodes.borrow() != nodes {
            let shape = |v: &[Node]| v.iter().map(|n| if let Node::Collection(c, name, _) = n { format!("{c}{name}") } else { format!("{:?}", std::mem::discriminant(n)) }).collect::<Vec<_>>();
            let same = shape(&w.nodes.borrow()) == shape(&nodes) && nodes.iter().zip(w.nodes.borrow().iter()).all(|(a, b)| match (a, b) {
                (Node::Kind(a, _), Node::Kind(b, _)) => a == b,
                _ => true,
            });
            *w.nodes.borrow_mut() = nodes;
            if same {
                // Only the numbers changed.
                let all = NSIndexSet::indexSetWithIndexesInRange(NSRange::new(0, w.nodes.borrow().len()));
                w.side.table.reloadDataForRowIndexes_columnIndexes(&all, &NSIndexSet::indexSetWithIndex(0));
            } else {
                w.side.table.reloadData();
            }
        }
        let at = w.nodes.borrow().iter().position(|n| n.is(&p));
        w.side.select(at.or(Some(1)), false);
        w.list.scroll.setHidden(grid || entries.is_empty());
        w.grid.scroll.setHidden(!grid || entries.is_empty());
        w.blank.view.setHidden(!entries.is_empty());
        if entries.is_empty() {
            w.blank.show(&nothing(&p));
        }
        if grid {
            let ids = entries.iter().filter_map(|e| if let Entry::Item(i) = e { Some(*i) } else { None }).collect();
            *w.entries.borrow_mut() = entries;
            w.grid.show(ids, &before);
        } else if *w.entries.borrow() != entries {
            *w.entries.borrow_mut() = entries;
            w.list.table.reloadData();
            w.select(&before);
        } else {
            let seen = w.list.on_screen();
            for i in seen {
                let e = w.entries.borrow().get(i).copied();
                if let (Some(Entry::Item(id)), Some(c)) = (e, w.list.cell::<rows::LineCell>(i)) {
                    if let Some(l) = line_of(id, &p) {
                        c.show(&l);
                    }
                }
            }
        }
        w.win.setTitle(&s(&head.0));
        w.win.setSubtitle(&s(&head.1));
        w.quiet.set(false);
    });
    // The place shown is gone: back to everything.
    let lost = win(|w| {
        let p = w.place.borrow();
        (p.collection > 0 || p.kind.is_some()) && p.query.trim().is_empty() && !w.nodes.borrow().iter().any(|n| n.is(&p))
    })
    .unwrap_or(false);
    if lost {
        return go(Node::Kind(None, 0));
    }
    show_detail();
}

fn go(n: Node) {
    let moved = win(|w| {
        let mut p = w.place.borrow_mut();
        let (c, k) = match n {
            Node::Collection(c, ..) => (c, None),
            Node::Kind(k, _) => (0, k),
            Node::Head(_) => return false,
        };
        let moved = (p.collection, p.kind) != (c, k);
        (p.collection, p.kind) = (c, k);
        p.zone = zone();
        moved
    });
    if moved == Some(true) {
        refresh_all();
        choose_first();
        win(|w| w.list.table.scrollRowToVisible(0));
    }
}

fn side_picked() {
    if win(|w| w.quiet.get()).unwrap_or(true) {
        return;
    }
    if let Some(n) = win(|w| w.nodes.borrow().get(w.side.table.selectedRow().max(0) as usize).cloned()).flatten() {
        go(n);
    }
}

fn choose_first() {
    win(|w| {
        let first = w.entries.borrow().iter().find_map(|e| if let Entry::Item(i) = e { Some(*i) } else { None });
        w.quiet.set(true);
        let ids: Vec<ItemId> = first.into_iter().collect();
        if w.list.scroll.isHidden() {
            let all = w.entries.borrow().iter().filter_map(|e| if let Entry::Item(i) = e { Some(*i) } else { None }).collect();
            w.grid.show(all, &ids);
        } else {
            w.select(&ids);
        }
        w.quiet.set(false);
    });
    show_detail();
}

pub fn searched() {
    let q = win(|w| w.find.borrow().as_ref().map(|f| f.searchField().stringValue().to_string())).flatten().unwrap_or_default();
    let changed = win(|w| {
        let mut p = w.place.borrow_mut();
        let c = p.query != q;
        p.query = q;
        c
    });
    if changed == Some(true) {
        refresh_all();
        choose_first();
        win(|w| w.list.table.scrollRowToVisible(0));
    }
}

/// Puts the cursor in the search field.
pub fn find() {
    open();
    win(|w| {
        if let Some(f) = &*w.find.borrow() {
            f.beginSearchInteraction();
        }
    });
}

/// The history was swapped for another one. With `keep` the window goes back to everything, otherwise it closes.
pub fn world_changed(keep: bool) {
    win(|w| {
        *w.detail.shown.borrow_mut() = None;
        if let Some(u) = w.win.undoManager() {
            u.removeAllActions();
        }
        let mut p = w.place.borrow_mut();
        (p.collection, p.kind) = (0, None);
    });
    if keep {
        refresh_all();
        choose_first();
    } else if let Some(w) = window() {
        w.close();
        // Nothing made up stays behind for the next opening.
        win(|w| {
            w.entries.borrow_mut().clear();
            w.nodes.borrow_mut().clear();
        });
    }
}

pub fn show_kind(k: Shelf) {
    open();
    go(Node::Kind(Some(k), 0));
}

pub fn everything() {
    open();
    go(Node::Kind(None, 0));
}

fn chosen_changed() {
    show_detail();
}

/// What is chosen in the window.
fn chosen() -> Vec<ItemId> {
    win(|w| w.shown_ids()).unwrap_or_default()
}

/// A right click on a row that is not chosen is about that row.
fn take_clicked() {
    win(|w| {
        if w.list.scroll.isHidden() {
            return;
        }
        let r = w.list.table.clickedRow();
        if r >= 0 && !w.list.table.isRowSelected(r) {
            w.list.select(Some(r as usize), false);
        }
    });
}

fn show_detail() {
    let ids = chosen();
    let it = if let [id] = ids[..] { app::with(|e| e.lib.get(id).cloned()).flatten() } else { None };
    win(|w| {
        let d = &w.detail;
        for v in [&d.head, &d.stage] {
            v.setHidden(it.is_none());
        }
        d.blank.view.setHidden(it.is_some());
        match &it {
            Some(it) => {
                let (i, is_symbol) = icon(&magpie_core::ui::list::icon(it), 32.0);
                d.icon.setImage(Some(&i));
                d.icon.setContentTintColor(is_symbol.then(NSColor::controlAccentColor).as_deref());
                set_text(&d.name, &title(it));
                let mut f = facts(it, now());
                if !it.app.is_empty() {
                    f.insert(1, it.app.clone());
                }
                set_text(&d.facts, &f.join(" · "));
                d.note.show(&it.note);
                d.stage_top.setConstant(if it.note.is_empty() { 0.0 } else { 40.0 });
                // The page of a link can arrive later, and that changes what is shown.
                let now = (it.id, fnv(it.hash, it.page.as_bytes()));
                if *d.shown.borrow() != Some(now) {
                    panels::empty(&d.stage);
                    pin(&panels::view_of(it, size(400.0, 400.0), false), &d.stage, 0.0, 0.0, 0.0, 0.0);
                    *d.shown.borrow_mut() = Some(now);
                }
            }
            None => {
                panels::empty(&d.stage);
                *d.shown.borrow_mut() = None;
                d.note.show("");
                d.blank.show(&match ids.len() {
                    0 => Page::say(sym::ALL_KINDS, "No Selection", ""),
                    n => Page::say(sym::COPY, &format!("{n} Items Selected"), "Copy puts them on the clipboard together, in this order."),
                });
            }
        }
        if let Some(t) = w.win.toolbar() {
            t.validateVisibleItems();
        }
    });
}

pub fn tile_came(id: ItemId) {
    win(|w| w.grid.came(id));
}

/// The window closed: let go of what it showed.
pub fn closed() {
    win(|w| {
        if w.win.isVisible() {
            return;
        }
        panels::empty(&w.detail.stage);
        *w.detail.shown.borrow_mut() = None;
        if let Some(u) = w.win.undoManager() {
            u.removeAllActions();
        }
    });
    grid::forget();
    app::act(|e, _| {
        if e.session.is_none() && e.lib.empty_trash() {
            e.lib.touch_dirty();
            return vec![Fx::Save];
        }
        vec![]
    });
}

// ---- what can be done with the chosen entries --------------------------------------------------------------------------------

fn opens(it: &Item) -> bool {
    matches!(it.kind, Kind::Link | Kind::Email | Kind::Files)
}

/// Keys that work on the list itself. Everything else is in the menus.
fn pressed(code: u16) -> bool {
    match code {
        key::RETURN | key::ENTER => copy(),
        key::DELETE | key::FWD_DELETE => delete(),
        key::SPACE => float(),
        _ => return false,
    }
    true
}

/// Whether a menu item or a toolbar button makes sense now. None when it is not one of these.
pub fn allowed(what: Sel) -> Option<bool> {
    let ids = chosen();
    let one = ids.len() == 1;
    let open = is_open();
    Some(if what == sel!(copyItem:) || what == sel!(copy:) || what == sel!(deleteItem:) || what == sel!(pinItem:) {
        open && !ids.is_empty()
    } else if what == sel!(noteItem:) || what == sel!(floatItem:) {
        open && one
    } else if what == sel!(openItem:) {
        open && one && app::with(|e| e.lib.get(ids[0]).is_some_and(opens)).unwrap_or(false)
    } else {
        return None;
    })
}

pub fn copy() {
    let its: Vec<Item> = {
        let ids = chosen();
        app::with(|e| ids.iter().filter_map(|i| e.lib.get(*i)).cloned().collect()).unwrap_or_default()
    };
    if !its.is_empty() {
        clip::copy_entries(its);
    }
}

pub fn open_chosen() {
    if let [id] = chosen()[..] {
        app::open_entry(id);
    }
}

pub fn float() {
    if let [id] = chosen()[..] {
        panels::keep_on_screen(id);
    }
}

pub fn pin_chosen() {
    let ids = chosen();
    app::act(move |e, _| {
        let all = ids.iter().all(|i| e.lib.get(*i).is_some_and(|i| i.pinned));
        for id in ids {
            if e.lib.get(id).is_some_and(|i| i.pinned == all) {
                e.lib.toggle_pin(id);
            }
        }
        vec![Fx::Save]
    });
}

pub fn note() {
    if let [id] = chosen()[..] {
        dialogs::note(id);
    }
}

pub fn delete() {
    let ids = chosen();
    if ids.is_empty() {
        return;
    }
    // The one after the deleted ones is chosen next, as in other Mac lists.
    let next = win(|w| {
        let e = w.entries.borrow();
        let all: Vec<ItemId> = e.iter().filter_map(|e| if let Entry::Item(i) = e { Some(*i) } else { None }).collect();
        let last = all.iter().rposition(|i| ids.contains(i))?;
        all[last..].iter().find(|i| !ids.contains(i)).or_else(|| all[..last].iter().rev().find(|i| !ids.contains(i))).copied()
    })
    .flatten();
    let n = ids.len();
    app::act(move |e, _| {
        let mut fx = vec![Fx::Save];
        if e.lib.on_clipboard.is_some_and(|c| ids.contains(&c)) {
            e.lib.on_clipboard = None;
            fx.push(Fx::ClearClipboard);
        }
        e.lib.remove(&ids);
        fx
    });
    win(|w| {
        w.quiet.set(true);
        if w.list.scroll.isHidden() {
            let all = w.entries.borrow().iter().filter_map(|e| if let Entry::Item(i) = e { Some(*i) } else { None }).collect();
            w.grid.show(all, &next.into_iter().collect::<Vec<_>>());
        } else {
            w.select(&next.into_iter().collect::<Vec<_>>());
        }
        w.quiet.set(false);
        // Edit > Undo brings them back.
        if let Some(u) = w.win.undoManager() {
            let again = block2::RcBlock::new(move |_: std::ptr::NonNull<AnyObject>| {
                app::act(|e, _| {
                    e.lib.undo_remove();
                    vec![Fx::Save]
                });
            });
            unsafe { u.registerUndoWithTarget_handler(&w.win, &again) };
            u.setActionName(&s(if n == 1 { "Delete Item" } else { "Delete Items" }));
        }
    });
    show_detail();
}

/// What was deleted has now left the disk, so there is nothing left to undo.
pub fn trash_emptied() {
    win(|w| {
        if let Some(u) = w.win.undoManager() {
            u.removeAllActions();
        }
    });
}
