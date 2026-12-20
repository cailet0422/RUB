/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::HashMap;
use std::num::NonZeroUsize;

use stylo_atoms::Atom;

/// The default HTML marker and CSS counter(list-item) usually agree.
/// For unowned items and obsolete dir elements, only the former follows
/// HTML list ownership, while CSS generated content sees CSS resets.
#[derive(Clone, Copy)]
pub(super) enum Name<T> {
    Css(T),
    Marker,
}

/// CSS Lists § 4. A reset shadows counters from ancestors and replaces
/// an earlier reset among siblings. An increment or set modifies the
/// innermost counter, including one inherited from an ancestor.
#[derive(Default)]
pub(super) struct Counters {
    stacks: HashMap<Atom, Vec<Counter>>,
    markers: Vec<Counter>,
    introduced: Vec<Name<Atom>>,
    /// Descendants can read outside counters, but attempts to update
    /// them instantiate a new counter inside the containment boundary.
    boundary: usize,
    pub history: Vec<Snapshot>,
    automatic: Vec<AutoStart>,
    element: usize,
}

/// Only the innermost value can change while a counter is in scope.
/// Share its frozen ancestor chain among every counters() reference
/// instead of copying the whole stack at every generated pseudo-element.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Snapshot {
    pub value: i32,
    parent: Option<NonZeroUsize>,
    pub auto: Option<NonZeroUsize>,
}

impl Snapshot {
    pub fn ancestors(self, history: &[Self]) -> impl Iterator<Item = i32> {
        std::iter::successors(Some(self), |entry| {
            entry
                .parent
                .and_then(|index| history.get(index.get() - 1))
                .copied()
        })
        .map(|entry| entry.value)
    }
}

/// An automatically reversed counter needs the increments occurring
/// later in its scope. Keep a running displacement and the last step.
/// The first explicit set terminates automatic numbering. Resolve the
/// saved values after the traversal, without rescanning any subtrees.
#[derive(Default)]
struct AutoStart {
    displacement: i64,
    last_step: i32,
    last_element: usize,
    base: Option<i64>,
}

impl AutoStart {
    fn offset(&self) -> i64 {
        self.base
            .unwrap_or_else(|| -self.displacement - i64::from(self.last_step))
    }
}

enum Access {
    Read,
    Write,
    ListItem,
    Reset,
}

struct Counter {
    depth: usize,
    // An implicit list-item outside a list follows its parent. A CSS
    // reset or an ol/ul/menu owner instead propagates to descendants.
    implicit_list: bool,
    snapshot: Snapshot,
    reversed: bool,
}

pub(super) struct Scope {
    introduced: usize,
    previous_boundary: usize,
}

impl Counters {
    pub fn enter_children(&mut self, child_depth: usize, isolated: bool) -> Scope {
        let scope = Scope {
            introduced: self.introduced.len(),
            previous_boundary: self.boundary,
        };
        if isolated {
            self.boundary = child_depth;
        }
        scope
    }

    pub fn leave_children(&mut self, scope: Scope) {
        while self.introduced.len() > scope.introduced {
            match self.introduced.pop().unwrap() {
                Name::Css(name) => {
                    let stack = self.stacks.get_mut(&name).unwrap();
                    stack.pop();
                    if stack.is_empty() {
                        self.stacks.remove(&name);
                    }
                }
                Name::Marker => {
                    self.markers.pop();
                }
            }
        }
        self.boundary = scope.previous_boundary;
    }

    pub fn reset(&mut self, name: Name<&Atom>, depth: usize, value: i32, reversed: bool) {
        // Stylo reserves i32::MIN for reversed(name) without an integer.
        let (value, auto) = if reversed && value == i32::MIN {
            self.automatic.push(AutoStart::default());
            (0, NonZeroUsize::new(self.automatic.len()))
        } else {
            (value, None)
        };
        let current = self.ensure(name, depth, Access::Reset);
        current.snapshot.value = value;
        current.snapshot.auto = auto;
        current.reversed = reversed;
        current.implicit_list = false;
    }

    /// A single table lookup locates or creates a counter. Only the
    /// selected name can be shadowed, including at a style boundary.
    fn ensure(&mut self, name: Name<&Atom>, depth: usize, access: Access) -> &mut Counter {
        let stack = match name {
            Name::Css(name) => self.stacks.entry(name.clone()).or_default(),
            Name::Marker => &mut self.markers,
        };
        let can_reuse = stack.last().is_some_and(|current| match access {
            Access::Read => true,
            Access::Reset => current.depth == depth,
            Access::Write => current.depth >= self.boundary,
            // <https://html.spec.whatwg.org/multipage/grouping-content.html#list-owner>
            Access::ListItem => {
                current.depth >= self.boundary && (!current.implicit_list || current.depth == depth)
            }
        });
        if !can_reuse {
            let parent = match name {
                Name::Css(name) => {
                    self.introduced.push(Name::Css(name.clone()));
                    stack.last().and_then(|previous| {
                        self.history.push(previous.snapshot);
                        NonZeroUsize::new(self.history.len())
                    })
                }
                Name::Marker => {
                    // counters() needs ancestor snapshots, but a normal
                    // marker uses only the innermost ordinal.
                    self.introduced.push(Name::Marker);
                    None
                }
            };
            stack.push(Counter {
                depth,
                implicit_list: matches!(access, Access::ListItem),
                snapshot: Snapshot {
                    parent,
                    ..Snapshot::default()
                },
                reversed: false,
            });
        }
        stack.last_mut().unwrap()
    }

    pub fn begin_element(&mut self) {
        self.element += 1;
    }

    pub fn increment(&mut self, name: Name<&Atom>, depth: usize, explicit_step: Option<i32>) {
        let access = if matches!(name, Name::Marker) && explicit_step.is_none() {
            Access::ListItem
        } else {
            Access::Write
        };
        let counter = self.ensure(name, depth, access);
        let step = explicit_step.unwrap_or(if counter.reversed { -1 } else { 1 });
        counter.snapshot.value = counter.snapshot.value.saturating_add(step);
        if step != 0
            && let Some(id) = counter.snapshot.auto
        {
            let state = &mut self.automatic[id.get() - 1];
            state.last_step = step;
            state.last_element = self.element;
            state.displacement += i64::from(step);
        }
    }

    pub fn set(&mut self, name: Name<&Atom>, depth: usize, value: i32) {
        let counter = self.ensure(name, depth, Access::Write);
        counter.snapshot.value = value;
        if let Some(id) = counter.snapshot.auto.take() {
            let state = &mut self.automatic[id.get() - 1];
            let step = if state.last_element == self.element {
                0
            } else {
                state.last_step
            };
            state.base = Some(i64::from(value) - state.displacement - i64::from(step));
        }
    }

    pub fn resolve_marker(&self, id: NonZeroUsize, value: i32) -> i32 {
        let ordinal = self.automatic[id.get() - 1].offset() + i64::from(value);
        ordinal.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    pub fn resolve<'a>(&'a mut self, entries: impl Iterator<Item = &'a mut Snapshot>) {
        if self.automatic.is_empty() {
            return;
        }
        for entry in entries.chain(self.history.iter_mut()) {
            if let Some(id) = entry.auto.take() {
                let value = self.automatic[id.get() - 1].offset() + i64::from(entry.value);
                entry.value = value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            }
        }
    }

    pub fn snapshot(&mut self, name: Name<&Atom>, depth: usize) -> Snapshot {
        self.ensure(name, depth, Access::Read).snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::{Counters, Name};
    use stylo_atoms::Atom;

    #[test]
    fn resets_distinguish_ancestors_from_siblings() {
        let name = Atom::from("x");
        let mut counters = Counters::default();
        counters.reset(Name::Css(&name), 0, 3, false);
        let siblings = counters.enter_children(1, false);
        counters.increment(Name::Css(&name), 1, Some(2));
        counters.reset(Name::Css(&name), 1, 10, true);
        counters.reset(Name::Css(&name), 1, 4, false);
        assert_eq!(
            counters
                .snapshot(Name::Css(&name), 1)
                .ancestors(&counters.history)
                .collect::<Vec<_>>(),
            [4, 5]
        );
        counters.leave_children(siblings);
        assert_eq!(counters.snapshot(Name::Css(&name), 0).value, 5);
    }

    #[test]
    fn unowned_items_use_their_parent_but_respect_explicit_resets() {
        let mut counters = Counters::default();
        counters.increment(Name::Marker, 1, None);
        let children = counters.enter_children(2, false);
        counters.increment(Name::Marker, 2, None);
        assert_eq!(counters.snapshot(Name::Marker, 2).value, 1);
        counters.leave_children(children);
        counters.increment(Name::Marker, 1, None);
        assert_eq!(counters.snapshot(Name::Marker, 1).value, 2);
        counters.reset(Name::Marker, 1, 7, false);
        counters.increment(Name::Marker, 3, None);
        assert_eq!(counters.snapshot(Name::Marker, 3).value, 8);
    }

    #[test]
    fn containment_reads_ancestors_and_scopes_writes() {
        let name = Atom::from("x");
        let mut counters = Counters::default();
        counters.reset(Name::Css(&name), 0, 3, false);
        let outside = counters.enter_children(1, true);
        assert_eq!(counters.snapshot(Name::Css(&name), 1).value, 3);
        counters.increment(Name::Css(&name), 1, Some(7));
        let normal = counters.enter_children(2, false);
        counters.increment(Name::Css(&name), 2, Some(1));
        counters.leave_children(normal);
        assert_eq!(counters.snapshot(Name::Css(&name), 1).value, 8);
        let inside = counters.enter_children(2, true);
        counters.increment(Name::Css(&name), 2, Some(11));
        assert_eq!(
            counters
                .snapshot(Name::Css(&name), 2)
                .ancestors(&counters.history)
                .collect::<Vec<_>>(),
            [11, 8, 3]
        );
        counters.leave_children(inside);
        assert_eq!(counters.snapshot(Name::Css(&name), 1).value, 8);
        counters.leave_children(outside);
        assert_eq!(counters.snapshot(Name::Css(&name), 0).value, 3);
    }

    #[test]
    fn marker_offsets_and_generated_values_are_independent() {
        let list_item = Atom::from("list-item");
        let mut counters = Counters::default();
        counters.reset(Name::Css(&list_item), 1, i32::MIN, true);
        counters.reset(Name::Marker, 1, i32::MIN, true);
        counters.increment(Name::Css(&list_item), 2, None);
        counters.increment(Name::Marker, 2, None);
        let first = counters.snapshot(Name::Marker, 2);
        let mut generated = [counters.snapshot(Name::Css(&list_item), 2)];
        // A nested dir resets only the CSS list-item counter.
        counters.reset(Name::Css(&list_item), 2, 0, false);
        counters.increment(Name::Css(&list_item), 3, None);
        counters.increment(Name::Marker, 3, None);
        assert_eq!(counters.resolve_marker(first.auto.unwrap(), first.value), 2);
        counters.resolve(generated.iter_mut());
        assert_eq!(generated[0].value, 1);
    }

    #[test]
    fn automatic_reverse_uses_last_step_and_stops_at_set() {
        let name = Atom::from("list-item");
        let mut counters = Counters::default();
        let mut values = Vec::new();
        counters.reset(Name::Css(&name), 0, i32::MIN, true);
        for step in [None, None, Some(-2)] {
            counters.begin_element();
            counters.increment(Name::Css(&name), 1, step);
            values.push(counters.snapshot(Name::Css(&name), 1));
        }
        counters.reset(Name::Css(&name), 0, i32::MIN, true);
        for value in [None, Some(7), None, Some(4)] {
            counters.begin_element();
            counters.increment(Name::Css(&name), 1, None);
            if let Some(value) = value {
                counters.set(Name::Css(&name), 1, value);
            }
            values.push(counters.snapshot(Name::Css(&name), 1));
        }
        counters.resolve(values.iter_mut());
        assert_eq!(
            values.iter().map(|v| v.value).collect::<Vec<_>>(),
            [5, 4, 2, 8, 7, 6, 4]
        );
    }
}
