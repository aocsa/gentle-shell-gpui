//! What is the person's own survives the app: seen threads, the panel opened
//! once, projects off the list.

// Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
use gpui_kit::TestAppContext;

/// App restart keeps what was seen, what opened and what was taken off.
#[gpui_kit::test]
fn a_restart_keeps_what_is_the_person_s_own(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let path = dir.0.join(super::own::FILE);
    cx.update(|cx| {
        super::load(Some(path.clone()), cx);
        super::change_own(cx, |own| own.see("p1", "t1", 42));
        super::change_own(cx, |own| own.open("p1"));
        super::change_own(cx, |own| own.set_removed("p2", true));
    });
    // The app starts again.
    cx.update(|cx| {
        super::load(Some(path.clone()), cx);
        let own = super::get(cx).unwrap().own();
        assert_eq!(own.seen("p1").get("t1"), Some(&42));
        assert!(own.opened("p1") && own.removed("p2"));
    });
}
