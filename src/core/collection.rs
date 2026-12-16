use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delta {
    Insert(usize),
    Remove(usize),
    Update(usize),
    Reset,
}

pub struct Collection<T> {
    items: Vec<T>,
    journal: Vec<Delta>,
    dirty: bool,
}

impl<T> Collection<T> {
    pub fn new(items: Vec<T>) -> Self {
        let journal = if items.len() > 256 {
            vec![Delta::Reset]
        } else {
            (0..items.len()).map(Delta::Insert).collect()
        };
        Self {
            items,
            journal,
            dirty: true,
        }
    }

    pub fn get(&self) -> &[T] {
        &self.items
    }

    /// Changes applied since the last update pass, in order.
    pub fn journal(&self) -> &[Delta] {
        &self.journal
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
        self.journal.clear();
    }

    fn record(&mut self, delta: Delta) {
        if self.journal.len() >= 256 {
            self.journal.clear();
            self.journal.push(Delta::Reset);
        } else {
            self.journal.push(delta);
        }
        self.dirty = true;
    }

    pub fn push(&mut self, item: T) {
        let idx = self.items.len();
        self.items.push(item);
        self.record(Delta::Insert(idx));
    }

    pub fn insert(&mut self, index: usize, item: T) {
        self.items.insert(index, item);
        self.record(Delta::Insert(index));
    }

    pub fn remove(&mut self, index: usize) -> T {
        let item = self.items.remove(index);
        self.record(Delta::Remove(index));
        item
    }

    pub fn update(&mut self, index: usize, item: T) {
        self.items[index] = item;
        self.record(Delta::Update(index));
    }

    pub fn set(&mut self, items: Vec<T>) {
        self.items = items;
        self.record(Delta::Reset);
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.record(Delta::Reset);
    }

    pub fn take_journal(&mut self) -> Vec<Delta> {
        if self.journal.len() > 256 {
            self.journal.clear();
            self.journal.push(Delta::Reset);
        }
        std::mem::take(&mut self.journal)
    }
}

impl<T: Default> Default for Collection<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            journal: Vec::new(),
            dirty: true,
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Collection<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collection")
            .field("items", &self.items)
            .field("journal", &self.journal)
            .field("dirty", &self.dirty)
            .finish()
    }
}
