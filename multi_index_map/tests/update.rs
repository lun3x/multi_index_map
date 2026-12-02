use multi_index_map::MultiIndexMap;

#[derive(MultiIndexMap, PartialEq, Debug)]
#[multi_index_derive(Debug)]
struct TestElement {
    #[multi_index(hashed_non_unique)]
    field1: i32,
    field2: f64,
    #[multi_index(hashed_unique)]
    field3: u32,
    field4: String,
    #[multi_index(hashed_non_unique)]
    field5: String,
}

#[test]
fn test_non_unique_update() {
    let mut map = MultiIndexTestElementMap::default();
    for i in 0..10 {
        if i % 2 == 0 {
            map.insert(TestElement {
                field1: 42,
                field2: f64::from(i),
                field3: i,
                field4: i.to_string(),
                field5: "42".to_string(),
            });
        } else {
            map.insert(TestElement {
                field1: 37,
                field2: f64::from(i),
                field3: i,
                field4: i.to_string(),
                field5: "37".to_string(),
            });
        }
    }

    let refs = map.update_by_field1(&37, |field2, field4| {
        *field2 = 99.0;
        *field4 = "NinetyNine".to_string();
    });
    for r in &refs {
        assert_eq!(r.field2, 99.0);
        assert_eq!(r.field4, "NinetyNine");
    }

    let refs: Vec<&TestElement> = map.get_by_field1(&42).collect();
    for (i, r) in refs.iter().enumerate() {
        assert_eq!(r.field2, i as f64 * 2.0);
        assert_eq!(r.field4, (i * 2).to_string());
    }
}

#[test]
fn test_non_unique_update_borrow() {
    let mut map = MultiIndexTestElementMap::default();
    for i in 0..10 {
        if i % 2 == 0 {
            map.insert(TestElement {
                field1: 42,
                field2: f64::from(i),
                field3: i,
                field4: i.to_string(),
                field5: "42".to_string(),
            });
        } else {
            map.insert(TestElement {
                field1: 37,
                field2: f64::from(i),
                field3: i,
                field4: i.to_string(),
                field5: "37".to_string(),
            });
        }
    }

    let refs = map.update_by_field5("37", |field2, field4| {
        *field2 = 99.0;
        *field4 = "NinetyNine".to_string();
    });
    for r in &refs {
        assert_eq!(r.field2, 99.0);
        assert_eq!(r.field4, "NinetyNine");
    }

    let refs: Vec<&TestElement> = map.get_by_field1(&42).collect();
    for (i, r) in refs.iter().enumerate() {
        assert_eq!(r.field2, i as f64 * 2.0);
        assert_eq!(r.field4, (i * 2).to_string());
    }
}

#[test]
fn test_unique_update() {
    let mut map = MultiIndexTestElementMap::default();
    for i in 0..10 {
        if i % 2 == 0 {
            map.insert(TestElement {
                field1: 42,
                field2: f64::from(i),
                field3: i,
                field4: i.to_string(),
                field5: "42".to_string(),
            });
        } else {
            map.insert(TestElement {
                field1: 37,
                field2: f64::from(i),
                field3: i,
                field4: i.to_string(),
                field5: "37".to_string(),
            });
        }
    }

    let elem = map.update_by_field3(&0, |field2, field4| {
        *field2 = 99.0;
        *field4 = "NinetyNine".to_string();
    });

    assert_eq!(
        elem,
        Some(&TestElement {
            field1: 42,
            field2: 99.0,
            field3: 0,
            field4: "NinetyNine".to_string(),
            field5: "42".to_string()
        })
    );

    let elem = map.get_by_field3(&1);

    assert_eq!(
        elem,
        Some(&TestElement {
            field1: 37,
            field2: 1.0,
            field3: 1,
            field4: 1.to_string(),
            field5: "37".to_string()
        })
    );
}

#[derive(Debug, PartialEq, Clone)]
struct SubPayload {
    score: u32,
}

#[derive(MultiIndexMap, Debug)]
#[multi_index_derive(Debug)]
#[multi_index_synthetic(hashed_non_unique(bucket: u32))]
#[multi_index_synthetic(hashed_non_unique(score_band: u32))]
struct SyntheticElement {
    #[multi_index(hashed_non_unique)]
    group: u32,
    #[multi_index(hashed_unique)]
    id: u32,
    label: String,
    payload: SubPayload,
}

impl SyntheticElement {
    const fn bucket(&self) -> u32 {
        self.group / 10
    }

    const fn score_band(&self) -> u32 {
        self.payload.score / 10
    }

    fn new(group: u32, id: u32) -> SyntheticElement {
        SyntheticElement {
            group,
            id,
            label: format!("e{id}"),
            payload: SubPayload { score: 0 },
        }
    }
}

#[test]
fn test_update_by_non_unique_updates_unindexed_and_keeps_indexes() {
    let mut map = MultiIndexSyntheticElementMap::default();
    map.insert(SyntheticElement::new(11, 1));
    map.insert(SyntheticElement::new(12, 2));
    map.insert(SyntheticElement::new(21, 3));

    let refs = map.update_by_group(&11, |label, payload| {
        label.push('!');
        payload.score += 5;
    });
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].label, "e1!");
    assert_eq!(refs[0].payload.score, 5);

    // Unindexed updates must not disturb lookups on the indexed fields.
    assert_eq!(map.get_by_group(&11).count(), 1);
    assert_eq!(map.get_by_id(&1).map(|e| e.label.as_str()), Some("e1!"));
    assert_eq!(map.get_by_bucket(&1).count(), 2);
    assert_eq!(map.len(), 3);
}

#[test]
fn test_update_by_non_unique_applies_to_every_match() {
    let mut map = MultiIndexSyntheticElementMap::default();
    map.insert(SyntheticElement::new(11, 1));
    map.insert(SyntheticElement::new(11, 2));
    map.insert(SyntheticElement::new(12, 3));

    let mut calls = 0;
    let refs = map.update_by_group(&11, |_label, payload| {
        calls += 1;
        payload.score = 7;
    });
    assert_eq!(calls, 2);
    assert_eq!(refs.len(), 2);
    assert!(refs.iter().all(|e| e.payload.score == 7 && e.group == 11));

    let untouched = map.get_by_id(&3).unwrap();
    assert_eq!(untouched.payload.score, 0);
}

#[test]
fn test_update_by_non_unique_missing_key_is_noop() {
    let mut map = MultiIndexSyntheticElementMap::default();
    map.insert(SyntheticElement::new(11, 1));

    let mut called = false;
    let refs = map.update_by_group(&99, |_label, _payload| called = true);
    assert!(refs.is_empty());
    assert!(!called);
    assert_eq!(map.get_by_id(&1).unwrap().payload.score, 0);
}

#[test]
fn test_update_by_unique_updates_and_missing_key() {
    let mut map = MultiIndexSyntheticElementMap::default();
    map.insert(SyntheticElement::new(11, 1));

    let elem = map
        .update_by_id(&1, |label, payload| {
            *label = "renamed".to_string();
            payload.score = 9;
        })
        .unwrap();
    assert_eq!(elem.label, "renamed");
    assert_eq!(elem.payload.score, 9);
    assert_eq!(map.get_by_group(&11).next().unwrap().label, "renamed");

    let mut called = false;
    assert!(map.update_by_id(&42, |_, _| called = true).is_none());
    assert!(!called);
}

#[test]
fn test_update_by_then_remove_by_synthetic_index() {
    let mut map = MultiIndexSyntheticElementMap::default();
    map.insert(SyntheticElement::new(11, 1));
    map.insert(SyntheticElement::new(15, 2));

    map.update_by_group(&11, |_label, payload| payload.score = 3);

    let removed = map.remove_by_bucket(&1);
    assert_eq!(removed.len(), 2);
    assert!(map.is_empty());
    assert!(map.get_by_id(&1).is_none());
}

#[test]
fn test_update_by_non_unique_maintains_synthetic_index_over_unindexed_field() {
    let mut map = MultiIndexSyntheticElementMap::default();
    map.insert(SyntheticElement::new(11, 1));
    map.insert(SyntheticElement::new(11, 2));
    map.insert(SyntheticElement::new(12, 3));

    map.update_by_group(&11, |_label, payload| payload.score = 25);

    assert_eq!(
        map.get_by_score_band(&0).map(|e| e.id).collect::<Vec<_>>(),
        vec![3]
    );
    let mut bands: Vec<u32> = map.get_by_score_band(&2).map(|e| e.id).collect();
    bands.sort();
    assert_eq!(bands, vec![1, 2]);
    assert_eq!(map.get_by_score_band(&0).count(), 1);
}

#[test]
fn test_update_by_unique_maintains_synthetic_index_over_unindexed_field() {
    let mut map = MultiIndexSyntheticElementMap::default();
    map.insert(SyntheticElement::new(11, 1));

    map.update_by_id(&1, |_label, payload| payload.score = 40)
        .unwrap();

    assert_eq!(map.get_by_score_band(&0).count(), 0);
    assert_eq!(
        map.get_by_score_band(&4).map(|e| e.id).collect::<Vec<_>>(),
        vec![1]
    );
}
