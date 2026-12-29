//! Fallback popup menu for platforms without an OS-native popup (e.g. Linux).
//!
//! It renders gpui-component's drawn [`PopupMenu`] through an overlay held by
//! [`Root`]. Unlike a real native menu it is clipped to the window, but it keeps
//! the [`super::NativeMenu`] API working on every platform.

use gpui::{
    App, Context, DismissEvent, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Pixels,
    Point, Render, Subscription, Window, anchored, deferred, div, px,
};

use crate::menu::{PopupMenu, PopupMenuItem};
use crate::root::Root;

use super::NativeMenuItem;

/// Overlay held by [`Root`] that renders the active fallback popup menu, if any.
pub(crate) struct FallbackMenuOverlay {
    active: Option<ActiveMenu>,
}

struct ActiveMenu {
    menu: Entity<PopupMenu>,
    position: Point<Pixels>,
    _subscription: Subscription,
}

impl FallbackMenuOverlay {
    pub(crate) fn new() -> Self {
        Self { active: None }
    }

    /// Build a [`PopupMenu`] from `items` and show it anchored at `position`.
    ///
    /// `action_context` is the focus handle the selected action is dispatched
    /// to, matching the native backends (which dispatch to the window's focus).
    #[allow(dead_code)] // Only used where the native menu falls back (e.g. Linux).
    fn show(
        &mut self,
        items: Vec<NativeMenuItem>,
        position: Point<Pixels>,
        action_context: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = build_popup(items, action_context, window, cx);

        let subscription = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.active = None;
            cx.notify();
        });
        menu.focus_handle(cx).focus(window, cx);

        self.active = Some(ActiveMenu {
            menu,
            position,
            _subscription: subscription,
        });
        cx.notify();
    }
}

/// Recursively build a [`PopupMenu`] entity from native menu items.
#[allow(dead_code)] // Only used where the native menu falls back (e.g. Linux).
fn build_popup(
    items: Vec<NativeMenuItem>,
    action_context: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    PopupMenu::build(window, cx, move |mut menu, window, cx| {
        if let Some(handle) = action_context.clone() {
            menu = menu.action_context(handle);
        }
        for item in items {
            menu = match item {
                NativeMenuItem::Separator => menu.separator(),
                NativeMenuItem::Item {
                    label,
                    disabled,
                    checked,
                    icon: Some(icon),
                    action: Some(action),
                } => menu.item(
                    PopupMenuItem::new(label)
                        .icon(*icon)
                        .action(action)
                        .disabled(disabled)
                        .checked(checked),
                ),
                NativeMenuItem::Item {
                    label,
                    disabled,
                    checked,
                    icon: None,
                    action: Some(action),
                } => menu.menu_with_check_and_disabled(label, checked, action, disabled),
                NativeMenuItem::Item { action: None, .. } => menu,
                NativeMenuItem::Submenu {
                    label,
                    disabled,
                    items,
                } => {
                    let submenu = build_popup(items, action_context.clone(), window, cx);
                    menu.item(PopupMenuItem::submenu(label, submenu).disabled(disabled))
                }
            };
        }
        menu
    })
}

impl Render for FallbackMenuOverlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut root = div();
        if let Some(active) = self.active.as_ref() {
            root = root.child(
                deferred(
                    anchored()
                        .position(active.position)
                        .snap_to_window_with_margin(px(8.))
                        .child(active.menu.clone()),
                )
                // Nothing in the window covers a native menu.
                .with_priority(usize::MAX),
            );
        }
        root
    }
}

/// Show the fallback popup menu through [`Root`]'s overlay.
#[allow(dead_code)] // Only called where the native menu falls back (e.g. Linux).
pub(super) fn show(
    items: Vec<NativeMenuItem>,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let action_context = window.focused(cx);
    let Some(overlay) = Root::native_menu_overlay(window, cx) else {
        return;
    };
    overlay.update(cx, |overlay, cx| {
        overlay.show(items, position, action_context, window, cx);
    });
}

#[cfg(all(test, not(any(target_os = "macos", target_os = "windows"))))]
mod tests {
    use super::*;
    use crate::native_menu::NativeMenu;
    use gpui::{
        AppContext as _, InteractiveElement as _, Modifiers, MouseButton, Styled as _,
        TestAppContext,
    };

    gpui::actions!(fallback_menu_tests, [Chosen]);

    /// Something like a dialog over the whole window.
    struct Covered {
        focus: FocusHandle,
        pressed: bool,
        chosen: bool,
    }

    impl Render for Covered {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let cover = div().absolute().inset_0().occlude().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.pressed = true),
            );
            div()
                .size_full()
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &Chosen, _, _| this.chosen = true))
                .child(deferred(cover).with_priority(3))
        }
    }

    #[gpui::test]
    fn test_menu_is_over_everything(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let covered = cx.new(|cx| Covered {
                focus: cx.focus_handle(),
                pressed: false,
                chosen: false,
            });
            covered.read(cx).focus.clone().focus(window, cx);
            view = Some(covered.clone());
            Root::new(covered, window, cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let menu = NativeMenu::new().menu("Choose", Box::new(Chosen));
            menu.show(gpui::point(px(100.), px(100.)), window, cx);
        });
        cx.run_until_parked();
        cx.simulate_click(gpui::point(px(120.), px(115.)), Modifiers::none());
        view.unwrap().read_with(cx, |view, _| {
            assert_eq!((view.pressed, view.chosen), (false, true));
        });
    }
}
