//! The durable counters of the mods (`counter`), which `a.count` changes and `f.count` reads. They are part of the
//! progression the save keeps, not of the routine. Not in the original.

use crate::callbacks::CounterChange;
use crate::date::Date;
use openosaka_content::native_save::MAX_COUNTERS;
use openosaka_content::save::SavedCounter;
use openosaka_rules::tables::{CounterDef, CounterReset};
use std::sync::Arc;

/// A counter that is not 0, as a save request keeps it. Cloning allocates nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterRecord {
    /// `<mod>:<slug>`.
    pub name: Arc<str>,
    /// Its value.
    pub value: u32,
    /// The date of its last change, as [`SavedCounter::day`].
    pub day: u32,
}

impl CounterRecord {
    /// The record the save encodes.
    pub fn saved(&self) -> SavedCounter<'_> {
        SavedCounter { name: &self.name, value: self.value, day: self.day }
    }
}

#[derive(Debug, Clone)]
struct Declared {
    record: CounterRecord,
    max: u32,
    reset: CounterReset,
}

impl Declared {
    /// The value on `today`.
    fn on(&self, today: Date) -> u32 {
        if self.reset == CounterReset::Day && self.record.day != day_of(today) {
            0
        } else {
            self.record.value.min(self.max)
        }
    }
}

/// `date` as a save writes it.
fn day_of(date: Date) -> u32 {
    u32::from(date.year()) * 10_000 + u32::from(date.month()) * 100 + u32::from(date.day())
}

/// The counters of the rules in force, and the records of those no rule declares.
#[derive(Debug, Clone, Default)]
pub struct Counters {
    /// In declaration order.
    declared: Vec<Declared>,
    /// Places in `declared` in the order of their names: a mod reads its counters by name many times an update.
    by_name: Vec<usize>,
    /// Records of counters of mods that are off, kept for when they are back.
    unknown: Vec<CounterRecord>,
    dropped: usize,
}

impl Counters {
    /// No counter at all.
    pub const EMPTY: Self = Self { declared: Vec::new(), by_name: Vec::new(), unknown: Vec::new(), dropped: 0 };

    /// The counters `defs` declare with the values `saved` holds. A record no counter has is kept as far as the save
    /// has room beside every declared one, so that writing it never fails; [`Self::dropped`] counts the others.
    pub fn from_save(defs: &[CounterDef], saved: &[SavedCounter<'_>]) -> Self {
        let declared: Vec<Declared> = defs
            .iter()
            .map(|def| Declared {
                record: CounterRecord { name: def.name.as_str().into(), value: 0, day: 0 },
                max: def.max,
                reset: def.reset,
            })
            .collect();
        let mut by_name: Vec<usize> = (0..declared.len()).collect();
        by_name.sort_by(|&a, &b| declared[a].record.name.cmp(&declared[b].record.name));
        let mut counters = Self { declared, by_name, unknown: Vec::new(), dropped: 0 };
        for record in saved {
            if let Some(counter) = counters.find_mut(record.name) {
                counter.record.value = record.value;
                counter.record.day = record.day;
            } else {
                counters.unknown.push(CounterRecord { name: record.name.into(), value: record.value, day: record.day });
            }
        }
        let room = MAX_COUNTERS.saturating_sub(counters.declared.len());
        counters.dropped = counters.unknown.len().saturating_sub(room);
        counters.unknown.truncate(room);
        counters
    }

    /// The place in `declared` of the counter `name`.
    fn place(&self, name: &str) -> Option<usize> {
        self.by_name
            .binary_search_by(|&at| (*self.declared[at].record.name).cmp(name))
            .ok()
            .map(|found| self.by_name[found])
    }

    fn find_mut(&mut self, name: &str) -> Option<&mut Declared> {
        self.place(name).map(|at| &mut self.declared[at])
    }

    /// The value of the counter `name` on `today`; `None` when no rule declares it.
    pub fn value(&self, name: &str, today: Date) -> Option<u32> {
        self.place(name).map(|at| self.declared[at].on(today))
    }

    /// The largest value of the counter `name`; `None` when no rule declares it.
    pub fn max(&self, name: &str) -> Option<u32> {
        self.place(name).map(|at| self.declared[at].max)
    }

    /// Applies `change` to the counter `name` on `today`, which stays from 0 to its `max`; whether its value changed. An
    /// unknown name changes nothing.
    pub(crate) fn change(&mut self, name: &str, change: CounterChange, today: Date) -> bool {
        let Some(counter) = self.find_mut(name) else {
            return false;
        };
        let before = counter.on(today);
        let after = change.after(before, counter.max);
        if after == before {
            return false;
        }
        counter.record.value = after;
        counter.record.day = day_of(today);
        true
    }

    /// Sets the counter `name` to `value`, at most its `max`, as of `today`; `false` when no rule declares it.
    pub fn set(&mut self, name: &str, value: u32, today: Date) -> bool {
        let Some(counter) = self.find_mut(name) else {
            return false;
        };
        counter.record.value = value.min(counter.max);
        counter.record.day = day_of(today);
        true
    }

    /// The values of the counters that reset when she wakes, in declaration order. The catch-up of the time the game was
    /// closed can reset them after the save was read, so a routine image holds them.
    pub(crate) fn wake_values(&self) -> impl Iterator<Item = u32> {
        self.declared.iter().filter(|counter| counter.reset == CounterReset::Wake).map(|counter| counter.record.value)
    }

    /// [`Self::wake_values`], to change them.
    pub(crate) fn wake_values_mut(&mut self) -> impl Iterator<Item = &mut u32> {
        self.declared
            .iter_mut()
            .filter(|counter| counter.reset == CounterReset::Wake)
            .map(|counter| &mut counter.record.value)
    }

    /// The actor woke up: the counters that reset then go back to 0.
    pub(crate) fn wake(&mut self) {
        self.wake_values_mut().for_each(|value| *value = 0);
    }

    /// What a save writes: every declared counter that is not 0, then the kept records.
    pub fn records(&self) -> impl Iterator<Item = &CounterRecord> {
        self.declared.iter().map(|counter| &counter.record).filter(|record| record.value > 0).chain(&self.unknown)
    }

    /// The records of counters no rule declares.
    pub fn kept(&self) -> &[CounterRecord] {
        &self.unknown
    }

    /// How many records of counters of mods that are off the next save leaves out, for lack of room.
    pub fn dropped(&self) -> usize {
        self.dropped
    }
}
