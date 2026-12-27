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
    /// If the input was painted with the keyboard, and has not lost it since.
    pub(super) focused: bool,
    epoch: usize,

    _task: Task<()>,
}

impl BlinkCursor {
    pub fn new(focus_handle: FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // However it was started, it does not go on in an input without the keyboard.
        cx.observe_in(&cx.entity(), window, move |this, _, window, cx| {
            if !window.is_window_active() || !focus_handle.is_focused(window) {
                this.stop(cx);
            } else if !this.focused && !this.paused {
                // The input is still focused, but it is hidden.
                this._task = Task::ready(());
            }
        })
        .detach();

        Self {
            visible: false,
            paused: false,
            focused: false,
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
        self.focused = false;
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
        input::{Input, InputState, OtpInput, OtpState},
    };
    use gpui::{
        AppContext as _, Entity, Focusable as _, IntoElement, ParentElement as _, Render,
        TestAppContext, VisualTestContext, div,
    };
    use std::{cell::Cell, rc::Rc};

    struct TwoInputs {
        input: Entity<InputState>,
        code: Entity<OtpState>,
        hidden: bool,
        renew: bool,
    }

    impl Render for TwoInputs {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if std::mem::take(&mut self.renew) {
                self.input = cx.new(|cx| InputState::new(window, cx));
                self.input.update(cx, |input, cx| input.focus(window, cx));
            }
            div()
                .children((!self.hidden).then(|| Input::new(&self.input)))
                .children((!self.hidden).then(|| OtpInput::new(&self.code)))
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
        let code = view.read_with(cx, |view, cx| view.code.focus_handle(cx));
        cx.update(|window, cx| code.focus(window, cx));
    };
    const FOCUS_AND_LEAVE: Step = |view, cx| {
        let code = view.read_with(cx, |view, cx| view.code.focus_handle(cx));
        update(view, cx, |input, window, cx| {
            input.focus(window, cx);
            code.focus(window, cx);
        });
    };
    const FOCUS_AND_SET_VALUE: Step = |view, cx| {
        update(view, cx, |input, window, cx| {
            input.focus(window, cx);
            input.set_value("a", window, cx);
        });
    };
    // A new input that gets the keyboard while the window is drawn.
    const RENEW: Step = |view, cx| view.update(cx, |view, _| view.renew = true);
    const FOCUS_CODE: Step = LEAVE;
    const SET_CODE: Step = |view, cx| {
        let code = view.read_with(cx, |view, _| view.code.clone());
        cx.update(|window, cx| code.update(cx, |code, cx| code.set_value("1", window, cx)));
    };
    const HIDE: Step = |view, cx| view.update(cx, |view, _| view.hidden = true);
    const DEACTIVATE: Step = |_, cx| cx.deactivate_window();
    const ACTIVATE: Step = |_, cx| cx.update(|window, _| window.activate_window());
    const WAIT: Step = |_, cx| cx.executor().advance_clock(INTERVAL);

    fn run(steps: &[Step], cx: &mut TestAppContext) -> (Entity<TwoInputs>, VisualTestContext) {
        cx.update(crate::init);
        let mut view = None;
        let window = cx.add_window(|window, cx| {
            let inputs = cx.new(|cx| TwoInputs {
                input: cx.new(|cx| InputState::new(window, cx)),
                code: cx.new(|cx| OtpState::new(4, window, cx)),
                hidden: false,
                renew: false,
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
        (view, cx)
    }

    /// How often the input notifies in the next 10 intervals.
    fn notified<T: 'static>(input: &Entity<T>, cx: &mut VisualTestContext) -> usize {
        let count = Rc::new(Cell::new(0));
        let _subscription = cx.update(|_, cx| {
            let count = count.clone();
            cx.observe(input, move |_, _| count.set(count.get() + 1))
        });
        for _ in 0..10 {
            cx.executor().advance_clock(INTERVAL);
            cx.run_until_parked();
        }
        count.get()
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
            &[HIDE, FOCUS],
            &[FOCUS, HIDE, DEACTIVATE, ACTIVATE],
            &[FOCUS, DEACTIVATE, HIDE, ACTIVATE],
            // A pause that has begun ends.
            &[FOCUS, HIDE, SET_VALUE, WAIT],
            &[FOCUS, HIDE, MOVE, WAIT],
            &[FOCUS, DEACTIVATE],
            &[FOCUS, DEACTIVATE, MOVE],
            &[DEACTIVATE, FOCUS],
        ];
        for (ix, steps) in ways.iter().enumerate() {
            let (view, mut cx) = run(steps, cx);
            let input = view.read_with(&cx, |view, _| view.input.clone());
            let cursor = input.read_with(&cx, |input, _| input.blink_cursor.clone());
            assert!(
                cursor.read_with(&cx, |cursor, _| cursor._task.is_ready()),
                "way {ix}"
            );
            assert_eq!(notified(&input, &mut cx), 0, "way {ix}");
        }
    }

    #[gpui::test]
    fn test_code_input_blinks_only_with_the_keyboard(cx: &mut TestAppContext) {
        let ways: &[(&[Step], usize)] = &[
            (&[FOCUS_CODE], 10),
            (&[FOCUS_CODE, FOCUS], 0),
            (&[FOCUS_CODE, FOCUS, SET_CODE], 0),
            (&[FOCUS_CODE, HIDE], 0),
            (&[FOCUS_CODE, HIDE, DEACTIVATE, ACTIVATE], 0),
            (&[FOCUS_CODE, DEACTIVATE, HIDE, ACTIVATE], 0),
            (&[FOCUS_CODE, DEACTIVATE], 0),
        ];
        for (ix, (steps, expected)) in ways.iter().enumerate() {
            let (view, mut cx) = run(steps, cx);
            let code = view.read_with(&cx, |view, _| view.code.clone());
            assert_eq!(notified(&code, &mut cx), *expected, "way {ix}");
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
            (&[FOCUS_AND_SET_VALUE], "###.....#####.."),
            (&[RENEW], "#####.....#####"),
        ];
        for (ix, (steps, expected)) in ways.iter().enumerate() {
            let (view, mut cx) = run(steps, cx);
            let input = view.read_with(&cx, |view, _| view.input.clone());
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
