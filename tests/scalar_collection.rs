use rsfusion::core::*;

#[test]
fn scalar_new_is_dirty() {
    let s = Scalar::new(42u32);
    assert!(s.is_dirty());
    assert_eq!(s.get(), &42);
}

#[test]
fn scalar_clear_dirty() {
    let mut s = Scalar::new(1u32);
    assert!(s.is_dirty());
    s.clear_dirty();
    assert!(!s.is_dirty());
}

#[test]
fn scalar_set_marks_dirty() {
    let mut s = Scalar::new(0u32);
    s.clear_dirty();
    assert!(!s.is_dirty());
    s.set(10);
    assert!(s.is_dirty());
    assert_eq!(s.get(), &10);
}

#[test]
fn scalar_get_mut_marks_dirty() {
    let mut s = Scalar::new(0u32);
    s.clear_dirty();
    *s.get_mut() = 10;
    assert!(s.is_dirty());
    assert_eq!(s.get(), &10);
}

#[test]
fn scalar_default_is_dirty() {
    let s = Scalar::<u32>::default();
    assert!(s.is_dirty());
    assert_eq!(s.get(), &0);
}

#[test]
fn collection_new_produces_insert_deltas() {
    let c = Collection::new(vec!["a", "b", "c"]);
    assert_eq!(c.len(), 3);
    assert!(c.is_dirty());
    assert_eq!(c.get(), &["a", "b", "c"]);
}

#[test]
fn collection_push_journal() {
    let mut c = Collection::new(vec!["a"]);
    c.take_journal();
    c.push("b");
    assert!(c.is_dirty());
    let journal = c.take_journal();
    assert_eq!(journal, vec![Delta::Insert(1)]);
}

#[test]
fn collection_remove_journal() {
    let mut c = Collection::new(vec!["a", "b", "c"]);
    c.take_journal();
    let removed = c.remove(1);
    assert_eq!(removed, "b");
    assert_eq!(c.get(), &["a", "c"]);
    let journal = c.take_journal();
    assert_eq!(journal, vec![Delta::Remove(1)]);
}

#[test]
fn collection_update_journal() {
    let mut c = Collection::new(vec!["a", "b"]);
    c.take_journal();
    c.update(0, "x");
    assert_eq!(c.get(), &["x", "b"]);
    let journal = c.take_journal();
    assert_eq!(journal, vec![Delta::Update(0)]);
}

#[test]
fn collection_set_journal_reset() {
    let mut c = Collection::new(vec!["a", "b"]);
    c.take_journal();
    c.set(vec!["x", "y", "z"]);
    let journal = c.take_journal();
    assert_eq!(journal, vec![Delta::Reset]);
    assert_eq!(c.get(), &["x", "y", "z"]);
}

#[test]
fn collection_clear_journal_reset() {
    let mut c = Collection::new(vec!["a", "b"]);
    c.take_journal();
    c.clear();
    let journal = c.take_journal();
    assert_eq!(journal, vec![Delta::Reset]);
    assert!(c.is_empty());
}

#[test]
fn collection_take_journal_drains() {
    let mut c = Collection::new(vec!["a"]);
    c.push("b");
    let j1 = c.take_journal();
    assert!(!j1.is_empty());
    let j2 = c.take_journal();
    assert!(j2.is_empty());
}

#[test]
fn collection_journal_can_be_read_without_draining() {
    let mut c = Collection::new(vec!["a"]);
    c.take_journal();
    c.push("b");
    assert_eq!(c.journal(), &[Delta::Insert(1)]);
    assert_eq!(c.journal(), &[Delta::Insert(1)]);
    c.clear_dirty();
    assert!(!c.is_dirty());
    assert!(c.journal().is_empty());
}
