use crate::workspace::State;
use rune::{
    Cursor, El, Tx, el, text,
    tok::type_,
};

pub(super) fn button(
    key: impl Into<String>,
    label: impl Into<String>,
    dark: bool,
    click: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let t = super::theme::current_tok(dark);
    super::motion::press_feedback(
        el().key(key.into())
            .role("button")
            .focusable(true)
            .cursor(Cursor::Pointer)
            .px(10.0)
            .py(7.0)
            .radius(6.0)
            .hover(t.hover)
            .press(t.press)
            .child(text(label.into()).font(type_::LABEL).color(t.text))
            .on_press(click),
    )
}
