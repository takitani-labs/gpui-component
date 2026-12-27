use instant::Duration;
use gpui::{Context, FocusHandle, Pixels, Task, Window, px};

static INTERVAL: Duration = Duration::from_millis(500);
static PAUSE_DELAY: Duration = Duration::from_millis(300);

// On Windows, Linux, we should use integer to avoid blurry cursor.
#[cfg(not(target_os = "macos"))]
pub(super) const CURSOR_WIDTH: Pixels = px(2.);
#[cfg(target_os = "macos")]
pub(super) const CURSOR_WIDTH: Pixels = px(1.5);

/// To manage the Input cursor blinking.
///
/// It will start blinking with a interval of 500ms.
/// Every loop will notify the view to update the `visible`, and Input will observe this update to touch repaint.
///
/// The input painter will check if this in visible state, then it will draw the cursor.
pub(crate) struct BlinkCursor {
    visible: bool,
    paused: bool,
    epoch: usize,

    _task: Task<()>,
}

impl BlinkCursor {
    pub fn new(focus_handle: FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // However it was started, it does not go on in an input without the keyboard.
        cx.observe_in(&cx.entity(), window, move |this, _, window, cx| {
            if !window.is_window_active() || !focus_handle.is_focused(window) {
                this.stop(cx);
            }
        })
        .detach();

        Self {
            visible: false,
            paused: false,
            epoch: 0,
            _task: Task::ready(()),
        }
    }

    /// Start the blinking
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.blink(self.epoch, cx);
    }

    pub fn stop(&mut self, _: &mut Context<Self>) {
        self.visible = true;
        self.paused = false;
        self._task = Task::ready(());
    }

    fn next_epoch(&mut self) -> usize {
        self.epoch += 1;
        self.epoch
    }

    fn blink(&mut self, epoch: usize, cx: &mut Context<Self>) {
        if self.paused || epoch != self.epoch {
            self.visible = true;
            return;
        }

        self.visible = !self.visible;
        cx.notify();

        // Schedule the next blink
        let epoch = self.next_epoch();
        self._task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INTERVAL).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |this, cx| this.blink(epoch, cx));
            }
        });
    }

    pub fn visible(&self) -> bool {
        // Keep showing the cursor if paused
        self.paused || self.visible
    }

    /// Pause the blinking, and delay 500ms to resume the blinking.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        self.paused = true;
        self.visible = true;
        cx.notify();

        // delay 500ms to start the blinking
        let epoch = self.next_epoch();
        self._task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE_DELAY).await;

            if let Some(this) = this.upgrade() {
                this.update(cx, |this, cx| {
                    this.paused = false;
                    this.blink(epoch, cx);
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Root,
        input::{Input, InputState},
    };
    use gpui::{
        AppContext as _, Entity, IntoElement, ParentElement as _, Render, TestAppContext,
        VisualTestContext, div,
    };
    use std::{cell::Cell, rc::Rc};

    struct TwoInputs {
        input: Entity<InputState>,
        hidden: bool,
        other: Entity<InputState>,
    }

    impl Render for TwoInputs {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .children((!self.hidden).then(|| Input::new(&self.input)))
                .child(Input::new(&self.other))
        }
    }

    type Step = fn(&Entity<TwoInputs>, &mut VisualTestContext);

    fn update(
        view: &Entity<TwoInputs>,
        cx: &mut VisualTestContext,
        f: impl FnOnce(&mut InputState, &mut Window, &mut Context<InputState>),
    ) {
        let input = view.read_with(cx, |view, _| view.input.clone());
        cx.update(|window, cx| input.update(cx, |input, cx| f(input, window, cx)));
    }

    const FOCUS: Step = |view, cx| update(view, cx, |input, window, cx| input.focus(window, cx));
    const TYPE: Step = |view, cx| update(view, cx, |input, _, cx| input.pause_blink_cursor(cx));
    const SET_VALUE: Step = |view, cx| update(view, cx, |input, w, cx| input.set_value("a", w, cx));
    const MOVE: Step = |view, cx| update(view, cx, |input, _, cx| input.move_to(0, None, cx));
    const LEAVE: Step = |view, cx| {
        let other = view.read_with(cx, |view, cx| view.other.read(cx).focus_handle.clone());
        cx.update(|window, cx| other.focus(window, cx));
    };
    const FOCUS_AND_LEAVE: Step = |view, cx| {
        let other = view.read_with(cx, |view, cx| view.other.read(cx).focus_handle.clone());
        update(view, cx, |input, window, cx| {
            input.focus(window, cx);
            other.focus(window, cx);
        });
    };
    const HIDE: Step = |view, cx| view.update(cx, |view, _| view.hidden = true);
    const SHOW: Step = |view, cx| view.update(cx, |view, _| view.hidden = false);
    const DEACTIVATE: Step = |_, cx| cx.deactivate_window();
    const ACTIVATE: Step = |_, cx| cx.update(|window, _| window.activate_window());
    const WAIT: Step = |_, cx| cx.executor().advance_clock(INTERVAL);

    fn run(steps: &[Step], cx: &mut TestAppContext) -> (Entity<InputState>, VisualTestContext) {
        cx.update(crate::init);
        let mut view = None;
        let window = cx.add_window(|window, cx| {
            let inputs = cx.new(|cx| TwoInputs {
                input: cx.new(|cx| InputState::new(window, cx)),
                hidden: false,
                other: cx.new(|cx| InputState::new(window, cx)),
            });
            view = Some(inputs.clone());
            Root::new(inputs, window, cx)
        });
        let view = view.unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        for step in [ACTIVATE].iter().chain(steps) {
            step(&view, &mut cx);
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        (view.read_with(&cx, |view, _| view.input.clone()), cx)
    }

    #[gpui::test]
    fn test_input_without_the_keyboard_does_not_blink(cx: &mut TestAppContext) {
        let ways: &[&[Step]] = &[
            &[FOCUS, LEAVE],
            &[FOCUS, TYPE, LEAVE],
            &[FOCUS, WAIT, LEAVE, WAIT, SET_VALUE],
            &[FOCUS, LEAVE, MOVE],
            &[MOVE],
            &[FOCUS_AND_LEAVE],
            &[FOCUS, HIDE],
            &[FOCUS, HIDE, DEACTIVATE, ACTIVATE, LEAVE, SHOW, WAIT],
            &[FOCUS, DEACTIVATE],
            &[FOCUS, DEACTIVATE, MOVE],
            &[DEACTIVATE, FOCUS],
        ];
        for (ix, steps) in ways.iter().enumerate() {
            let (input, mut cx) = run(steps, cx);
            let cursor = input.read_with(&cx, |input, _| input.blink_cursor.clone());
            assert!(
                cursor.read_with(&cx, |cursor, _| cursor._task.is_ready()),
                "way {ix}"
            );

            let notified = Rc::new(Cell::new(false));
            let _subscription = cx.update(|_, cx| {
                let notified = notified.clone();
                cx.observe(&input, move |_, _| notified.set(true))
            });
            for _ in 0..10 {
                cx.executor().advance_clock(INTERVAL);
                cx.run_until_parked();
            }
            assert!(!notified.get(), "way {ix}");
        }
    }

    #[gpui::test]
    fn test_input_with_the_keyboard_blinks(cx: &mut TestAppContext) {
        let ways: &[(&[Step], &str)] = &[
            (&[FOCUS], ".....#####....."),
            // Typing keeps the caret in sight.
            (&[FOCUS, TYPE], "###.....#####.."),
            (&[FOCUS, WAIT, TYPE], "###.....#####.."),
            (&[FOCUS, LEAVE, WAIT, FOCUS], "#####.....#####"),
            (&[FOCUS, TYPE, LEAVE, WAIT, FOCUS], "#####.....#####"),
            (&[FOCUS, DEACTIVATE, WAIT, ACTIVATE], "#####.....#####"),
        ];
        for (ix, (steps, expected)) in ways.iter().enumerate() {
            let (input, mut cx) = run(steps, cx);
            let shown = (0..15).map(|_| {
                let shown = cx.update(|window, cx| input.read(cx).show_cursor(window, cx));
                cx.executor().advance_clock(INTERVAL / 5);
                cx.run_until_parked();
                if shown { '#' } else { '.' }
            });
            assert_eq!(shown.collect::<String>(), *expected, "way {ix}");
        }
    }
}
