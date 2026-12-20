/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::HashMap;
use std::num::NonZeroUsize;

use stylo_atoms::Atom;

/// CSS Lists § 4. A reset shadows counters from ancestors and replaces
/// an earlier reset among siblings. An increment or set modifies the
/// innermost counter, including one inherited from an ancestor.
#[derive(Default)]
pub(super) struct Counters {
    stacks: HashMap<Atom, Vec<Counter>>,
    introduced: Vec<Atom>,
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
    auto: Option<NonZeroUsize>,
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

struct Counter {
    depth: usize,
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
            let name = self.introduced.pop().unwrap();
            let stack = self.stacks.get_mut(&name).unwrap();
            stack.pop();
            if stack.is_empty() {
                self.stacks.remove(&name);
            }
        }
        self.boundary = scope.previous_boundary;
    }

    pub fn reset(&mut self, name: &Atom, depth: usize, value: i32, reversed: bool) {
        // Stylo reserves i32::MIN for reversed(name) without an integer.
        let (value, auto) = if reversed && value == i32::MIN {
            self.automatic.push(AutoStart::default());
            (0, NonZeroUsize::new(self.automatic.len()))
        } else {
            (value, None)
        };
        let stack = self.stacks.entry(name.clone()).or_default();
        if let Some(current) = stack.last_mut()
            && current.depth == depth
        {
            current.snapshot.value = value;
            current.snapshot.auto = auto;
            current.reversed = reversed;
        } else {
            self.introduced.push(name.clone());
            let parent = stack.last().and_then(|previous| {
                self.history.push(previous.snapshot);
                NonZeroUsize::new(self.history.len())
            });
            stack.push(Counter {
                depth,
                snapshot: Snapshot {
                    value,
                    parent,
                    auto,
                },
                reversed,
            });
        }
    }

    fn ensure(&mut self, name: &Atom, depth: usize) -> &mut Counter {
        let stack = self.stacks.entry(name.clone()).or_default();
        if stack.is_empty() {
            self.introduced.push(name.clone());
            stack.push(Counter {
                depth,
                snapshot: Snapshot::default(),
                reversed: false,
            });
        }
        stack.last_mut().unwrap()
    }

    pub fn begin_element(&mut self) {
        self.element += 1;
    }

    fn writable(&mut self, name: &Atom, depth: usize) -> &mut Counter {
        let boundary = self.boundary;
        if self.ensure(name, depth).depth < boundary {
            self.reset(name, depth, 0, false);
        }
        self.stacks.get_mut(name).unwrap().last_mut().unwrap()
    }

    pub fn increment(&mut self, name: &Atom, depth: usize, explicit_step: Option<i32>) {
        let counter = self.writable(name, depth);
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

    pub fn set(&mut self, name: &Atom, depth: usize, value: i32) {
        let counter = self.writable(name, depth);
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

    pub fn snapshot(&mut self, name: &Atom, depth: usize) -> Snapshot {
        self.ensure(name, depth).snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::Counters;
    use stylo_atoms::Atom;

    #[test]
    fn resets_distinguish_ancestors_from_siblings() {
        let name = Atom::from("x");
        let mut counters = Counters::default();
        counters.reset(&name, 0, 3, false);
        let siblings = counters.enter_children(1, false);
        counters.increment(&name, 1, Some(2));
        counters.reset(&name, 1, 10, true);
        counters.reset(&name, 1, 4, false);
        assert_eq!(
            counters
                .snapshot(&name, 1)
                .ancestors(&counters.history)
                .collect::<Vec<_>>(),
            [4, 5]
        );
        counters.leave_children(siblings);
        assert_eq!(counters.snapshot(&name, 0).value, 5);
    }

    #[test]
    fn containment_reads_ancestors_and_scopes_writes() {
        let name = Atom::from("x");
        let mut counters = Counters::default();
        counters.reset(&name, 0, 3, false);
        let outside = counters.enter_children(1, true);
        assert_eq!(counters.snapshot(&name, 1).value, 3);
        counters.increment(&name, 1, Some(7));
        let normal = counters.enter_children(2, false);
        counters.increment(&name, 2, Some(1));
        counters.leave_children(normal);
        assert_eq!(counters.snapshot(&name, 1).value, 8);
        let inside = counters.enter_children(2, true);
        counters.increment(&name, 2, Some(11));
        assert_eq!(
            counters
                .snapshot(&name, 2)
                .ancestors(&counters.history)
                .collect::<Vec<_>>(),
            [11, 8, 3]
        );
        counters.leave_children(inside);
        assert_eq!(counters.snapshot(&name, 1).value, 8);
        counters.leave_children(outside);
        assert_eq!(counters.snapshot(&name, 0).value, 3);
    }

    #[test]
    fn automatic_reverse_uses_last_step_and_stops_at_set() {
        let name = Atom::from("list-item");
        let mut counters = Counters::default();
        let mut values = Vec::new();
        counters.reset(&name, 0, i32::MIN, true);
        for step in [None, None, Some(-2)] {
            counters.begin_element();
            counters.increment(&name, 1, step);
            values.push(counters.snapshot(&name, 1));
        }
        counters.reset(&name, 0, i32::MIN, true);
        for value in [None, Some(7), None, Some(4)] {
            counters.begin_element();
            counters.increment(&name, 1, None);
            if let Some(value) = value {
                counters.set(&name, 1, value);
            }
            values.push(counters.snapshot(&name, 1));
        }
        counters.resolve(values.iter_mut());
        assert_eq!(
            values.iter().map(|v| v.value).collect::<Vec<_>>(),
            [5, 4, 2, 8, 7, 6, 4]
        );
    }
}
