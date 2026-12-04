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
        let journal = (0..items.len()).map(Delta::Insert).collect();
        Self {
            items,
            journal,
            dirty: true,
        }
    }

    pub fn get(&self) -> &[T] {
        &self.items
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
    }

    pub fn push(&mut self, item: T) {
        let idx = self.items.len();
        self.items.push(item);
        self.journal.push(Delta::Insert(idx));
        self.dirty = true;
    }

    pub fn insert(&mut self, index: usize, item: T) {
        self.items.insert(index, item);
        self.journal.push(Delta::Insert(index));
        self.dirty = true;
    }

    pub fn remove(&mut self, index: usize) -> T {
        let item = self.items.remove(index);
        self.journal.push(Delta::Remove(index));
        self.dirty = true;
        item
    }

    pub fn update(&mut self, index: usize, item: T) {
        self.items[index] = item;
        self.journal.push(Delta::Update(index));
        self.dirty = true;
    }

    pub fn set(&mut self, items: Vec<T>) {
        self.items = items;
        self.journal.push(Delta::Reset);
        self.dirty = true;
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.journal.push(Delta::Reset);
        self.dirty = true;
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
