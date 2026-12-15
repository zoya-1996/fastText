//! The system asking the app to quit: at logout, restart and shutdown, and
//! from the Dock's menu.
//!
//! GPUI answers that request for the app, and its answer is yes. A document
//! with unsaved changes would then be gone without a word. The question the
//! app asks before it closes one is asked on the way through its own Quit
//! command and its own window, and this request comes by neither.
//!
//! So the app answers for itself. With nothing unsaved the answer is yes.
//! With something unsaved it is no, and the app asks its usual question;
//! once every document is saved or given up it quits by itself.
//!
//! The system also takes "later" for an answer, which would let a logout go
//! on by itself once the question is settled. It is not given: while that
//! answer is pending the system runs the app's main thread in a mode of its
//! own, and whether everything GPUI does there still runs in it could not be
//! tried. A logout that has to be asked for twice is better than one that
//! hangs.

use std::cell::{Cell, RefCell};

thread_local! {
    // All of this is the main thread's: the system asks there, and the
    // window lives there. Per thread, so that tests running side by side
    // each have their own.

    /// Whether a document has changes that are not in its file.
    static UNSAVED: Cell<bool> = const { Cell::new(false) };
    /// Whether the user has decided what becomes of them, and the app is on
    /// its way out.
    static SETTLED: Cell<bool> = const { Cell::new(false) };
    /// What has the user asked, when quitting has to wait for them.
    static ASK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// What the system is told when it asks whether the app may quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Not now.
    Cancel,
    Now,
}

/// Says whether any document has changes that are not in its file.
pub fn set_unsaved(unsaved: bool) {
    UNSAVED.with(|flag| flag.set(unsaved));
}

/// Says that the user has decided about every unsaved document: quitting
/// may go ahead, whatever is still open.
pub fn settle() {
    SETTLED.with(|flag| flag.set(true));
}

/// Has `ask` called when the app is asked to quit and may not yet. It is to
/// put the question to the user, and to quit the app if they agree.
pub fn when_held_back(ask: impl Fn() + 'static) {
    ASK.with(|slot| *slot.borrow_mut() = Some(Box::new(ask)));
}

fn reply_for(settled: bool, unsaved: bool) -> Reply {
    if settled || !unsaved {
        Reply::Now
    } else {
        Reply::Cancel
    }
}

/// Answers the system asking whether the app may quit. Where it may not,
/// the user is asked what to do with what is unsaved.
pub fn asked() -> Reply {
    let reply = reply_for(SETTLED.with(Cell::get), UNSAVED.with(Cell::get));
    if reply == Reply::Cancel {
        ASK.with(|slot| {
            if let Some(ask) = slot.borrow().as_ref() {
                ask();
            }
        });
    }
    reply
}

/// Has the system's request to quit answered by [`asked`]. To be called
/// before the app runs. Answers whether that could be arranged; where it
/// could not, the request is answered as before.
#[cfg(target_os = "macos")]
pub fn install() -> bool {
    use objc2::{
        ffi,
        runtime::{AnyClass, AnyObject, Imp, Sel},
        sel,
    };

    /// `-[NSApplicationDelegate applicationShouldTerminate:]`. Its answers
    /// are `NSTerminateCancel` and `NSTerminateNow`.
    extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        match asked() {
            Reply::Cancel => 0,
            Reply::Now => 1,
        }
    }

    // GPUI's delegate, which it gives no say in this. The method is added
    // to its class before the delegate is made and set.
    let Some(delegate) = AnyClass::get(c"GPUIApplicationDelegate") else {
        return false;
    };
    let method = should_terminate as extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize;
    // SAFETY: the class is registered and never freed. The function has the
    // signature the encoding states: it returns an unsigned long, and takes
    // the receiver, the selector and one object.
    unsafe {
        let method: Imp = std::mem::transmute(method);
        ffi::class_addMethod(
            std::ptr::from_ref(delegate).cast_mut(),
            sel!(applicationShouldTerminate:),
            method,
            c"Q@:@".as_ptr(),
        )
        .as_bool()
    }
}

/// Only macOS asks in this way.
#[cfg(not(target_os = "macos"))]
pub fn install() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    #[test]
    fn the_app_may_quit_unless_something_unsaved_is_undecided() {
        assert_eq!(reply_for(false, false), Reply::Now);
        assert_eq!(reply_for(false, true), Reply::Cancel);
        assert_eq!(reply_for(true, true), Reply::Now);
        assert_eq!(reply_for(true, false), Reply::Now);
    }

    #[test]
    fn the_user_is_asked_only_when_quitting_is_held_back() {
        let asked_times = Rc::new(Cell::new(0));
        when_held_back({
            let asked_times = asked_times.clone();
            move || asked_times.set(asked_times.get() + 1)
        });

        assert_eq!(asked(), Reply::Now);
        assert_eq!(asked_times.get(), 0);

        set_unsaved(true);
        assert_eq!(asked(), Reply::Cancel);
        assert_eq!(asked(), Reply::Cancel);
        assert_eq!(asked_times.get(), 2);

        set_unsaved(false);
        assert_eq!(asked(), Reply::Now);
        set_unsaved(true);
        settle();
        assert_eq!(asked(), Reply::Now);
        assert_eq!(asked_times.get(), 2);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_request_can_be_answered_by_the_app_once() {
        // GPUI's delegate class is there, and does not answer the request
        // itself: the method is added, and is there to stay.
        assert!(install());
        assert!(!install());
    }
}
