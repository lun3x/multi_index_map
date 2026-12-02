use multi_index_map::MultiIndexMap;

#[derive(Hash, PartialEq, Eq, Clone, Debug)]
struct TestNonPrimitiveType(u64);

#[derive(Debug)]
struct TestSubElement {
    foo: u64,
}

#[derive(MultiIndexMap, Debug)]
#[multi_index_derive(Debug)]
#[multi_index_synthetic(hashed_non_unique(field4_foo: u64))]
struct TestElement {
    #[multi_index(hashed_non_unique)]
    field1: TestNonPrimitiveType,
    #[multi_index(ordered_unique)]
    field3: usize,
    field4: TestSubElement,
}
impl TestElement {
    const fn field4_foo(&self) -> u64 {
        self.field4.foo
    }
}

#[test]
fn test_insert_and_get_by_field1() {
    let mut map = MultiIndexTestElementMap::default();
    let elem1 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 0,
        field4: TestSubElement { foo: 0 },
    };
    let elem2 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 1,
        field4: TestSubElement { foo: 1 },
    };

    map.insert(elem2);
    map.insert(elem1);

    let elem2 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 1,
        field4: TestSubElement { foo: 1 },
    };
    map.try_insert(elem2).unwrap_err();

    let elems: Vec<&TestElement> = map.get_by_field1(&TestNonPrimitiveType(42)).collect();
    assert_eq!(elems.len(), 2);
    assert_eq!(map.len(), 2);
}

#[test]
fn test_insert_and_get_by_field4_foo() {
    let mut map = MultiIndexTestElementMap::default();
    let elem1 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 0,
        field4: TestSubElement { foo: 0 },
    };
    let elem2 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 1,
        field4: TestSubElement { foo: 2 },
    };

    map.insert(elem2);
    map.insert(elem1);

    let elem2 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 1,
        field4: TestSubElement { foo: 2 },
    };
    map.try_insert(elem2).unwrap_err();

    let elems: Vec<&TestElement> = map.get_by_field4_foo(&2).collect();
    assert_eq!(elems.len(), 1);
    assert_eq!(map.len(), 2);
}

#[test]
fn test_insert_and_remove_by_field1() {
    let mut map = MultiIndexTestElementMap::default();
    let elem1 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 0,
        field4: TestSubElement { foo: 0 },
    };
    let elem2 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 1,
        field4: TestSubElement { foo: 1 },
    };

    map.insert(elem2);
    map.insert(elem1);

    let elems = map.remove_by_field1(&TestNonPrimitiveType(42));
    assert_eq!(elems.len(), 2);
    assert!(map.is_empty());
}

#[test]
fn test_insert_and_modify_by_field3_and_get_by_field1() {
    let mut map = MultiIndexTestElementMap::default();
    let elem1 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 0,
        field4: TestSubElement { foo: 0 },
    };
    let elem2 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 1,
        field4: TestSubElement { foo: 1 },
    };

    map.insert(elem2);
    map.insert(elem1);

    map.modify_by_field3(&0, |e| e.field1 = TestNonPrimitiveType(43));

    let elems: Vec<&TestElement> = map.get_by_field1(&TestNonPrimitiveType(43)).collect();
    assert_eq!(elems.len(), 1);
    assert_eq!(map.len(), 2);
}

#[test]
fn test_insert_and_modify_by_field3_and_remove_by_field1() {
    let mut map = MultiIndexTestElementMap::default();
    let elem1 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 0,
        field4: TestSubElement { foo: 0 },
    };
    let elem2 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 1,
        field4: TestSubElement { foo: 1 },
    };

    map.insert(elem2);
    map.insert(elem1);

    map.modify_by_field3(&0, |e| e.field1 = TestNonPrimitiveType(43));

    let elems = map.remove_by_field1(&TestNonPrimitiveType(43));
    assert_eq!(elems.len(), 1);
    assert_eq!(map.len(), 1);
}

#[test]
fn test_insert_and_iter_by_field1() {
    let mut map = MultiIndexTestElementMap::default();
    let elem1 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 1,
        field4: TestSubElement { foo: 1 },
    };
    let elem2 = TestElement {
        field1: TestNonPrimitiveType(42),
        field3: 0,
        field4: TestSubElement { foo: 0 },
    };

    map.insert(elem2);
    map.insert(elem1);

    for (idx, elem) in map.iter_by_field1().enumerate() {
        // Elements remain in inserted order when they have a non_unique key
        assert_eq!(idx, elem.field3);
    }
}

impl TestElement {
    fn new(field1: u64, field3: usize, foo: u64) -> TestElement {
        TestElement {
            field1: TestNonPrimitiveType(field1),
            field3,
            field4: TestSubElement { foo },
        }
    }
}

fn synthetic_keys(map: &MultiIndexTestElementMap) -> Vec<(u64, usize)> {
    let mut v: Vec<_> = map
        .iter_by_field4_foo()
        .map(|e| (e.field4.foo, e.field3))
        .collect();
    v.sort();
    v
}

#[test]
fn test_get_by_field4_foo_groups_and_misses() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));
    map.insert(TestElement::new(2, 1, 7));
    map.insert(TestElement::new(3, 2, 8));

    let mut group: Vec<usize> = map.get_by_field4_foo(&7).map(|e| e.field3).collect();
    group.sort();
    assert_eq!(group, vec![0, 1]);
    assert_eq!(map.get_by_field4_foo(&8).count(), 1);
    assert_eq!(map.get_by_field4_foo(&9).count(), 0);
    assert_eq!(synthetic_keys(&map), vec![(7, 0), (7, 1), (8, 2)]);
}

#[test]
fn test_modify_by_field4_foo_updates_all_matches_and_reindexes() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));
    map.insert(TestElement::new(2, 1, 7));
    map.insert(TestElement::new(3, 2, 8));

    let modified = map.modify_by_field4_foo(&7, |e| e.field4.foo = 9);
    assert_eq!(modified.len(), 2);
    assert!(modified.iter().all(|e| e.field4.foo == 9));

    assert_eq!(map.get_by_field4_foo(&7).count(), 0);
    assert_eq!(map.get_by_field4_foo(&9).count(), 2);
    assert_eq!(map.get_by_field4_foo(&8).count(), 1);
    assert_eq!(map.len(), 3);
    assert_eq!(synthetic_keys(&map), vec![(8, 2), (9, 0), (9, 1)]);
}

#[test]
fn test_modify_by_field4_foo_missing_key_is_noop() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));

    let mut called = false;
    let modified = map.modify_by_field4_foo(&99, |_| called = true);
    assert!(modified.is_empty());
    assert!(!called);
    assert_eq!(map.get_by_field4_foo(&7).count(), 1);
}

#[test]
fn test_modify_by_field4_foo_updates_other_indexes() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));
    map.insert(TestElement::new(1, 1, 7));
    map.insert(TestElement::new(1, 2, 8));

    map.modify_by_field4_foo(&7, |e| e.field1 = TestNonPrimitiveType(5));

    assert_eq!(map.get_by_field1(&TestNonPrimitiveType(5)).count(), 2);
    assert_eq!(map.get_by_field1(&TestNonPrimitiveType(1)).count(), 1);
    // The synthetic index is untouched when the underlying value did not change.
    assert_eq!(map.get_by_field4_foo(&7).count(), 2);
}

#[test]
fn test_modify_by_field3_updates_synthetic_index() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));
    map.insert(TestElement::new(1, 1, 7));

    map.modify_by_field3(&0, |e| e.field4.foo = 8);

    assert_eq!(
        map.get_by_field4_foo(&7)
            .map(|e| e.field3)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(
        map.get_by_field4_foo(&8)
            .map(|e| e.field3)
            .collect::<Vec<_>>(),
        vec![0]
    );
}

#[test]
fn test_modify_by_field1_updates_synthetic_index() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));
    map.insert(TestElement::new(1, 1, 8));
    map.insert(TestElement::new(2, 2, 7));

    map.modify_by_field1(&TestNonPrimitiveType(1), |e| e.field4.foo += 10);

    assert_eq!(synthetic_keys(&map), vec![(7, 2), (17, 0), (18, 1)]);
}

#[test]
fn test_remove_by_field4_foo_cleans_other_indexes() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));
    map.insert(TestElement::new(2, 1, 7));
    map.insert(TestElement::new(3, 2, 8));

    let removed = map.remove_by_field4_foo(&7);
    assert_eq!(removed.len(), 2);
    assert_eq!(map.len(), 1);
    assert_eq!(map.get_by_field4_foo(&7).count(), 0);
    assert_eq!(map.get_by_field1(&TestNonPrimitiveType(1)).count(), 0);
    assert!(map.get_by_field3(&0).is_none());
    assert!(map.get_by_field3(&2).is_some());

    // Keys freed by removal can be reused.
    map.insert(TestElement::new(1, 0, 7));
    assert_eq!(map.get_by_field4_foo(&7).count(), 1);
}

#[test]
fn test_remove_by_field3_cleans_synthetic_index() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));
    map.insert(TestElement::new(2, 1, 7));

    map.remove_by_field3(&0);
    assert_eq!(
        map.get_by_field4_foo(&7)
            .map(|e| e.field3)
            .collect::<Vec<_>>(),
        vec![1]
    );
    map.remove_by_field3(&1);
    assert_eq!(map.get_by_field4_foo(&7).count(), 0);
    assert!(map.is_empty());
}

#[test]
fn test_update_by_field1_maintains_synthetic_index_over_unindexed_field() {
    let mut map = MultiIndexTestElementMap::default();
    map.insert(TestElement::new(1, 0, 7));
    map.insert(TestElement::new(1, 1, 7));
    map.insert(TestElement::new(2, 2, 8));

    let refs = map.update_by_field1(&TestNonPrimitiveType(1), |sub| sub.foo = 9);
    assert_eq!(refs.len(), 2);

    assert_eq!(map.get_by_field4_foo(&7).count(), 0);
    assert_eq!(synthetic_keys(&map), vec![(8, 2), (9, 0), (9, 1)]);
}
