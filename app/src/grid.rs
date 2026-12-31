//! Pictures and colours side by side, in Apple's collection view.
use crate::app::{self, store};
use crate::kit::*;
use crate::media;
use crate::util::{guard, in_background, now, on_main, Carry};
use magpie_core::color::Rgba;
use magpie_core::model::*;
use magpie_core::ui::list::Icon;
use magpie_core::ui::page::{Ink, Style};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, ClassType, DefinedClass, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};

const TILE: (f64, f64) = (148.0, 146.0);

struct Tile {
    frame: Retained<NSBox>,
    picture: Retained<NSImageView>,
    name: Retained<NSTextField>,
    when: Retained<NSTextField>,
}

#[derive(Default)]
struct TileIvars {
    parts: OnceCell<Tile>,
}

define_class!(
    #[unsafe(super(NSCollectionViewItem, NSViewController, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieTile"]
    #[ivars = TileIvars]
    struct TileItem;

    unsafe impl NSObjectProtocol for TileItem {}

    impl TileItem {
        #[unsafe(method_id(initWithNibName:bundle:))]
        fn init_nib(this: objc2::rc::Allocated<Self>, n: Option<&NSString>, b: Option<&NSBundle>) -> Option<Retained<Self>> {
            let this = this.set_ivars(TileIvars::default());
            unsafe { msg_send![super(this), initWithNibName: n, bundle: b] }
        }
        #[unsafe(method(loadView))]
        fn load_view(&self) {
            let v = plain(mtm());
            v.setFrame(area(TILE.0, TILE.1));
            v.setTranslatesAutoresizingMaskIntoConstraints(true);
            let made = guard("a picture tile", || {
                let (back, frame) = filled(10.0);
                let picture = image_view(None);
                for o in [NSLayoutConstraintOrientation::Horizontal, NSLayoutConstraintOrientation::Vertical] {
                    picture.setContentCompressionResistancePriority_forOrientation(1.0, o);
                    picture.setContentHuggingPriority_forOrientation(1.0, o);
                }
                let name = label("", Style::Callout, Ink::First);
                let when = label("", Style::Small, Ink::Second);
                top(&back, &v, 0.0);
                left(&back, &v, 0.0);
                right(&back, &v, 0.0);
                pin(&picture, &back, 7.0, 7.0, 7.0, 7.0);
                for l in [&name, &when] {
                    left(l, &v, 3.0);
                    right(l, &v, 3.0);
                }
                under(&name, &back, 6.0);
                under(&when, &name, 1.0);
                bottom(&when, &v, 0.0);
                for l in [&name, &when] {
                    l.setContentHuggingPriority_forOrientation(900.0, NSLayoutConstraintOrientation::Vertical);
                }
                Tile { frame, picture, name, when }
            });
            self.setView(&v);
            if let Some(t) = made {
                let _ = self.ivars().parts.set(t);
            }
        }
        #[unsafe(method(setSelected:))]
        fn set_selected(&self, on: bool) {
            let _: () = unsafe { msg_send![super(self), setSelected: on] };
            guard("a picture tile", || self.border());
        }
    }
);

impl TileItem {
    fn border(&self) {
        let Some(t) = self.ivars().parts.get() else { return };
        let on = self.isSelected();
        t.frame.setBorderWidth(if on { 3.0 } else { 0.0 });
        t.frame.setBorderColor(&NSColor::controlAccentColor());
    }
    fn show(&self, it: &Item) {
        // Asking for the view builds it.
        let v = self.view();
        let Some(t) = self.ivars().parts.get() else { return };
        let title = if it.note.is_empty() { magpie_core::ui::page::title(it) } else { it.note.clone() };
        let ago = ago(now(), it.used);
        if let Some(c) = (it.kind == Kind::Color).then(|| Rgba::parse(&it.text)).flatten() {
            t.frame.setFillColor(&colour(c));
            t.picture.setImage(None);
        } else {
            t.frame.setFillColor(&NSColor::quaternarySystemFillColor());
            t.picture.setImage(picture(it).as_deref());
        }
        set_text(&t.name, &title);
        set_text(&t.when, &ago);
        v.setAccessibilityLabel(Some(&s(&format!("{title}, {ago}"))));
        v.setToolTip(Some(&s(&title)));
        self.border();
    }
}

thread_local! {
    static PICTURES: RefCell<HashMap<ItemId, Retained<NSImage>>> = RefCell::default();
    static ASKED: RefCell<HashSet<ItemId>> = RefCell::default();
}

/// The picture at the size of a tile. The small one stands in until it has been read.
fn picture(it: &Item) -> Option<Retained<NSImage>> {
    let id = it.id;
    if let Some(i) = PICTURES.with(|p| p.borrow().get(&id).cloned()) {
        return Some(i);
    }
    if let (true, Some(st)) = (ASKED.with(|a| a.borrow_mut().insert(id)), store()) {
        let it = it.clone();
        in_background("tile picture", move || {
            let img = media::large(&it, &st, 480).map(Carry);
            on_main(move || {
                ASKED.with(|a| a.borrow_mut().remove(&id));
                if let Some(cg) = img.map(Carry::take) {
                    let i = NSImage::initWithCGImage_size(NSImage::alloc(), &cg, NSSize::ZERO);
                    PICTURES.with(|p| {
                        let mut p = p.borrow_mut();
                        if p.len() > 160 {
                            p.clear();
                        }
                        p.insert(id, i);
                    });
                    crate::history::tile_came(id);
                }
            });
        });
    }
    let b = it.thumb?;
    Some(icon(&Icon::Thumb(b), 96.0).0)
}

pub fn forget() {
    PICTURES.with(|p| p.borrow_mut().clear());
    ASKED.with(|p| p.borrow_mut().clear());
}

pub struct GridIvars {
    ids: RefCell<Vec<ItemId>>,
    picked: Box<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieGrid"]
    #[ivars = GridIvars]
    pub struct GridSource;

    unsafe impl NSObjectProtocol for GridSource {}

    unsafe impl NSCollectionViewDataSource for GridSource {
        #[unsafe(method(collectionView:numberOfItemsInSection:))]
        fn number(&self, _v: &NSCollectionView, _s: NSInteger) -> NSInteger {
            self.ivars().ids.borrow().len() as NSInteger
        }
        #[unsafe(method_id(collectionView:itemForRepresentedObjectAtIndexPath:))]
        fn item_for(&self, v: &NSCollectionView, p: &NSIndexPath) -> Retained<NSCollectionViewItem> {
            let i = v.makeItemWithIdentifier_forIndexPath(&s("tile"), p);
            guard("a picture tile", || {
                let id = self.ivars().ids.borrow().get(p.item() as usize).copied();
                let it = id.and_then(|id| app::with(|e| e.lib.get(id).cloned()).flatten());
                if let (Some(it), Some(t)) = (it, i.downcast_ref::<TileItem>()) {
                    t.show(&it);
                }
            });
            i
        }
    }

    unsafe impl NSCollectionViewDelegate for GridSource {
        #[unsafe(method(collectionView:didSelectItemsAtIndexPaths:))]
        fn selected(&self, _v: &NSCollectionView, _p: &NSSet<NSIndexPath>) {
            guard("choosing a picture", || (self.ivars().picked)());
        }
        #[unsafe(method(collectionView:didDeselectItemsAtIndexPaths:))]
        fn deselected(&self, _v: &NSCollectionView, _p: &NSSet<NSIndexPath>) {
            guard("choosing a picture", || (self.ivars().picked)());
        }
    }
);

struct GridViewIvars {
    twice: Box<dyn Fn()>,
    key: Box<dyn Fn(u16) -> bool>,
}

define_class!(
    #[unsafe(super(NSCollectionView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieGridView"]
    #[ivars = GridViewIvars]
    struct GridView;

    unsafe impl NSObjectProtocol for GridView {}

    impl GridView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), mouseDown: e] };
            if e.clickCount() == 2 {
                guard("a double click", || (self.ivars().twice)());
            }
        }
        /// A right click also chooses what it is on, so the menu is about that.
        #[unsafe(method_id(menuForEvent:))]
        fn menu_for(&self, e: &NSEvent) -> Option<Retained<NSMenu>> {
            guard("a right click", || {
                let at = self.indexPathForItemAtPoint(self.convertPoint_fromView(e.locationInWindow(), None))?;
                if !self.selectionIndexPaths().containsObject(&at) {
                    self.setSelectionIndexPaths(&NSSet::from_slice(&[&*at]));
                    if let Some(d) = self.delegate() {
                        d.collectionView_didSelectItemsAtIndexPaths(self, &NSSet::from_slice(&[&*at]));
                    }
                }
                self.menu()
            })
            .flatten()
        }
        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            let bare = !e.modifierFlags().intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option);
            if !(bare && guard("a key", || (self.ivars().key)(e.keyCode())).unwrap_or(false)) {
                let _: () = unsafe { msg_send![super(self), keyDown: e] };
            }
        }
    }
);

pub struct Grid {
    pub scroll: Retained<NSScrollView>,
    view: Retained<GridView>,
    source: Retained<GridSource>,
}

impl Grid {
    pub fn new(picked: impl Fn() + 'static, twice: impl Fn() + 'static, key: impl Fn(u16) -> bool + 'static) -> Grid {
        let m = mtm();
        let view = GridView::alloc(m).set_ivars(GridViewIvars { twice: Box::new(twice), key: Box::new(key) });
        let view: Retained<GridView> = unsafe { msg_send![super(view), initWithFrame: area(400.0, 400.0)] };
        let flow = NSCollectionViewFlowLayout::new(m);
        flow.setItemSize(size(TILE.0, TILE.1));
        flow.setMinimumInteritemSpacing(14.0);
        flow.setMinimumLineSpacing(16.0);
        flow.setSectionInset(NSEdgeInsets { top: 12.0, left: 16.0, bottom: 16.0, right: 16.0 });
        view.setCollectionViewLayout(Some(&flow));
        view.setSelectable(true);
        view.setAllowsMultipleSelection(true);
        view.setAllowsEmptySelection(true);
        view.setBackgroundColors(Some(&NSArray::from_slice(&[&*NSColor::clearColor()])));
        unsafe { view.registerClass_forItemWithIdentifier(Some(TileItem::class()), &s("tile")) };
        let source = GridSource::alloc(m).set_ivars(GridIvars { ids: RefCell::default(), picked: Box::new(picked) });
        let source: Retained<GridSource> = unsafe { msg_send![super(source), init] };
        view.setDataSource(Some(ProtocolObject::from_ref(&*source)));
        view.setDelegate(Some(ProtocolObject::from_ref(&*source)));
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(m), area(400.0, 400.0));
        scroll.setDocumentView(Some(&view));
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setTranslatesAutoresizingMaskIntoConstraints(false);
        Grid { scroll, view, source }
    }

    pub fn set_menu(&self, m: &NSMenu) {
        unsafe { self.view.setMenu(Some(m)) };
    }
    pub fn view(&self) -> &NSView {
        &self.view
    }

    /// Shows these, and keeps chosen what was chosen.
    pub fn show(&self, ids: Vec<ItemId>, chosen: &[ItemId]) {
        if *self.source.ivars().ids.borrow() != ids {
            *self.source.ivars().ids.borrow_mut() = ids;
            self.view.reloadData();
        } else {
            for i in self.view.visibleItems().iter() {
                let id = self.view.indexPathForItem(&i).and_then(|p| self.source.ivars().ids.borrow().get(p.item() as usize).copied());
                let it = id.and_then(|id| app::with(|e| e.lib.get(id).cloned()).flatten());
                if let (Some(it), Some(t)) = (it, i.downcast_ref::<TileItem>()) {
                    t.show(&it);
                }
            }
        }
        if self.chosen() != chosen {
            let at: Vec<Retained<NSIndexPath>> = {
                let ids = self.source.ivars().ids.borrow();
                chosen.iter().filter_map(|c| ids.iter().position(|i| i == c)).map(|p| NSIndexPath::indexPathForItem_inSection(p as NSInteger, 0)).collect()
            };
            self.view.setSelectionIndexPaths(&NSSet::from_retained_slice(&at));
        }
    }

    pub fn chosen(&self) -> Vec<ItemId> {
        let mut at: Vec<usize> = self.view.selectionIndexPaths().iter().map(|p| p.item() as usize).collect();
        at.sort_unstable();
        let ids = self.source.ivars().ids.borrow();
        at.into_iter().filter_map(|i| ids.get(i).copied()).collect()
    }

    pub fn came(&self, id: ItemId) {
        let at = self.source.ivars().ids.borrow().iter().position(|i| *i == id);
        let Some(at) = at else { return };
        let p = NSIndexPath::indexPathForItem_inSection(at as NSInteger, 0);
        let it = app::with(|e| e.lib.get(id).cloned()).flatten();
        if let (Some(i), Some(it)) = (self.view.itemAtIndexPath(&p), it) {
            if let Some(t) = i.downcast_ref::<TileItem>() {
                t.show(&it);
            }
        }
    }
}
