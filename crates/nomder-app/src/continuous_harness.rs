//! Ordinary packaging has no external continuous-view test control.
use crate::workspace::{
    State,
    continuous_viewport::{Publication, Request},
};
use rune::Tx;

pub(crate) fn enabled() -> bool {
    false
}
pub(crate) fn service(_: &mut State, _: &mut Tx) {}
pub(crate) fn capture(event: Publication) -> Option<Publication> {
    Some(event)
}
pub(crate) fn applied(_: &Request) {}
