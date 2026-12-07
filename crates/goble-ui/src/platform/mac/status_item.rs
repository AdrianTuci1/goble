//! The macOS menu-bar extra (status item).
//!
//! The app's icon sits with the system items (battery, clock); clicking it
//! drops a small native menu with the active conversation, whether an agent is
//! running, and Open Goble / Quit. The item is created once and its two labels
//! are refreshed from the UI frame; everything here is main-thread AppKit.

use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering};

use objc2::runtime::AnyObject;
use objc2::{define_class, sel, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSData, NSObject, NSString};

static STATUS_ITEM: AtomicPtr<NSStatusItem> = AtomicPtr::new(null_mut());
static MENU: AtomicPtr<NSMenu> = AtomicPtr::new(null_mut());
static TITLE_ITEM: AtomicPtr<NSMenuItem> = AtomicPtr::new(null_mut());
static RUN_ITEM: AtomicPtr<NSMenuItem> = AtomicPtr::new(null_mut());

static APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/app-icon-placeholder.png");

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "GobleStatusHandler"]
    struct GobleStatusHandler;

    impl GobleStatusHandler {
        #[unsafe(method(open:))]
        fn open(&self, _sender: &AnyObject) {
            let Some(mtm) = MainThreadMarker::new() else { return };
            NSApplication::sharedApplication(mtm).activate();
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _sender: &AnyObject) {
            let Some(mtm) = MainThreadMarker::new() else { return };
            NSApplication::sharedApplication(mtm).terminate(None);
        }
    }
);

fn handler(mtm: MainThreadMarker) -> objc2::rc::Retained<GobleStatusHandler> {
    // Leaked on purpose: AppKit targets are unretained, and one handler is
    // created for the process lifetime.
    unsafe { objc2::msg_send![mtm.alloc::<GobleStatusHandler>(), init] }
}

/// Create the menu-bar item. Idempotent; call once on the main thread.
pub fn install() {
    if !STATUS_ITEM.load(Ordering::SeqCst).is_null() {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else { return };

    let data = NSData::with_bytes(APP_ICON_PNG);
    let image = NSImage::initWithData(mtm.alloc::<NSImage>(), &data);
    let bar = NSStatusBar::systemStatusBar();
    let item = bar.statusItemWithLength(NSVariableStatusItemLength);
    if let (Some(button), Some(image)) = (item.button(mtm), image.as_deref()) {
        button.setImage(Some(image));
    }

    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);

    let title = NSMenuItem::new(mtm);
    title.setEnabled(false);
    menu.addItem(&title);

    let run = NSMenuItem::new(mtm);
    run.setEnabled(false);
    menu.addItem(&run);

    menu.addItem(&NSMenuItem::separatorItem(mtm));

    let open = NSMenuItem::new(mtm);
    open.setTitle(&NSString::from_str("Open Goble"));
    unsafe { open.setTarget(Some(&handler(mtm))) };
    unsafe { open.setAction(Some(sel!(open:))) };
    menu.addItem(&open);

    let quit = NSMenuItem::new(mtm);
    quit.setTitle(&NSString::from_str("Quit Goble"));
    unsafe { quit.setTarget(Some(&handler(mtm))) };
    unsafe { quit.setAction(Some(sel!(quit:))) };
    menu.addItem(&quit);

    item.setMenu(Some(&menu));

    STATUS_ITEM.store(objc2::rc::Retained::into_raw(item), Ordering::SeqCst);
    MENU.store(objc2::rc::Retained::into_raw(menu), Ordering::SeqCst);
    TITLE_ITEM.store(
        objc2::rc::Retained::into_raw(title),
        Ordering::SeqCst,
    );
    RUN_ITEM.store(objc2::rc::Retained::into_raw(run), Ordering::SeqCst);
}

/// Refresh the two labels from the current frame. Cheap and idempotent; AppKit
/// only reads them when the menu opens.
pub fn update(conversation_title: &str, running: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let _ = mtm;
    let title = STATUS_ITEM.load(Ordering::SeqCst);
    if title.is_null() {
        return;
    }
    unsafe {
        let title_item = &*TITLE_ITEM.load(Ordering::SeqCst);
        let name = if conversation_title.trim().is_empty() {
            "Goble"
        } else {
            conversation_title.trim()
        };
        title_item.setTitle(&NSString::from_str(name));
        let run_item = &*RUN_ITEM.load(Ordering::SeqCst);
        run_item.setTitle(&NSString::from_str(if running {
            "Agent running"
        } else {
            "No agents running"
        }));
        run_item.setEnabled(running);
    }
}
