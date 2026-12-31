// SPDX-License-Identifier: GPL-3.0-or-later
//! A worker could enable a hook after ViceHook drops the plugin or stands down.
//! Stay on the script fiber, with one MinHook thread freeze per frame.

pub fn group<T>(
    hooks: impl IntoIterator<Item = T>,
    mut next_frame: impl FnMut(),
    mut install: impl FnMut(T) -> bool,
) -> bool {
    hooks.into_iter().all(|hook| {
        next_frame();
        install(hook)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_refusal_stops_its_group_and_the_next_group_gets_a_new_frame() {
        let frame = Cell::new(0);
        let mut calls = Vec::new();
        let wait = || frame.set(frame.get() + 1);
        let mut install = |hook| {
            calls.push((frame.get(), hook));
            hook != 2
        };
        assert!(!group([1, 2, 3], wait, &mut install));
        assert!(group([4, 5], wait, install));
        assert_eq!(calls, [(1, 1), (2, 2), (3, 4), (4, 5)]);
    }
}
