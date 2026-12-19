/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Repeatable CSS gap lists. Keep an automatic repeater as one group, expand
//! integer repeaters, and match the two sides of an automatic group exactly.

use super::{Animate, Procedure, ToAnimatedZero};
use crate::values::distance::{ComputeSquaredDistance, SquaredDistance};
use crate::values::generics::column::{ColumnCount, RuleItem, RuleList};
use thin_vec::ThinVec;

// Limit the work per sampled value even when co-prime lengths produce a
// very large LCM. Ordinary painting does not expand a list up front.
const MAX_ANIMATED_VALUES: usize = 4096;

struct Sequence<'a, T> {
    leading: Vec<&'a T>,
    auto: &'a [T],
    trailing: Vec<&'a T>,
}

impl<'a, T> Sequence<'a, T> {
    fn from_list(list: &'a RuleList<T, i32>) -> Result<Self, ()> {
        let mut seq = Self {
            leading: Vec::new(),
            auto: &[],
            trailing: Vec::new(),
        };
        let mut available = MAX_ANIMATED_VALUES;
        for (n, values) in list.parts() {
            let repeat = match n {
                None => 1,
                Some(ColumnCount::Auto) => {
                    available = available.checked_sub(values.len()).ok_or(())?;
                    seq.auto = values;
                    continue;
                }
                Some(ColumnCount::Integer(n)) => *n as usize,
            };
            let len = repeat.checked_mul(values.len()).ok_or(())?;
            available = available.checked_sub(len).ok_or(())?;
            let out = if seq.auto.is_empty() {
                &mut seq.leading
            } else {
                &mut seq.trailing
            };
            out.extend(values.iter().cycle().take(len));
        }
        Ok(seq)
    }

    fn pair(
        &self,
        other: &Self,
        mut emit: impl FnMut(&T, &T, bool) -> Result<(), ()>,
    ) -> Result<(), ()> {
        if self.auto.is_empty() && other.auto.is_empty() {
            let len = num_integer::lcm(self.leading.len(), other.leading.len());
            if len > MAX_ANIMATED_VALUES {
                return Err(());
            }
            for (a, b) in self
                .leading
                .iter()
                .cycle()
                .zip(other.leading.iter().cycle())
                .take(len)
            {
                emit(a, b, false)?;
            }
            return Ok(());
        }
        if self.auto.is_empty()
            || other.auto.is_empty()
            || self.leading.len() != other.leading.len()
            || self.trailing.len() != other.trailing.len()
        {
            return Err(());
        }
        let len = num_integer::lcm(self.auto.len(), other.auto.len());
        if self.leading.len() + len + self.trailing.len() > MAX_ANIMATED_VALUES {
            return Err(());
        }
        for (a, b) in self.leading.iter().zip(&other.leading) {
            emit(a, b, false)?;
        }
        for (a, b) in self
            .auto
            .iter()
            .cycle()
            .zip(other.auto.iter().cycle())
            .take(len)
        {
            emit(a, b, true)?;
        }
        for (a, b) in self.trailing.iter().zip(&other.trailing) {
            emit(a, b, false)?;
        }
        Ok(())
    }
}

impl<T: Animate> Animate for RuleList<T, i32> {
    fn animate(&self, other: &Self, procedure: Procedure) -> Result<Self, ()> {
        if let (Self::Single(a), Self::Single(b)) = (self, other) {
            return a.animate(b, procedure).map(Self::Single);
        }
        let mut items = ThinVec::new();
        Sequence::from_list(self)?.pair(&Sequence::from_list(other)?, |a, b, auto| {
            let v = a.animate(b, procedure)?;
            if !auto {
                items.push(RuleItem::Value(v));
            } else if let Some(RuleItem::Repeat(_, group)) = items.last_mut() {
                group.push(v);
            } else {
                items.push(RuleItem::Repeat(ColumnCount::Auto, thin_vec::thin_vec![v]));
            }
            Ok(())
        })?;
        Ok(Self::List(items))
    }
}

impl<T: ComputeSquaredDistance> ComputeSquaredDistance for RuleList<T, i32> {
    fn compute_squared_distance(&self, other: &Self) -> Result<SquaredDistance, ()> {
        if let (Self::Single(a), Self::Single(b)) = (self, other) {
            return a.compute_squared_distance(b);
        }
        let mut total = SquaredDistance::from_sqrt(0.0);
        Sequence::from_list(self)?.pair(&Sequence::from_list(other)?, |a, b, _| {
            total = total + a.compute_squared_distance(b)?;
            Ok(())
        })?;
        Ok(total)
    }
}

impl<T: ToAnimatedZero> ToAnimatedZero for RuleList<T, i32> {
    fn to_animated_zero(&self) -> Result<Self, ()> {
        match self {
            Self::Single(v) => v.to_animated_zero().map(Self::Single),
            Self::List(list) => list
                .iter()
                .map(|item| {
                    Ok(match item {
                        RuleItem::Value(v) => RuleItem::Value(v.to_animated_zero()?),
                        RuleItem::Repeat(count, v) => {
                            RuleItem::Repeat(*count, v.to_animated_zero()?)
                        }
                    })
                })
                .collect::<Result<_, _>>()
                .map(Self::List),
        }
    }
}
