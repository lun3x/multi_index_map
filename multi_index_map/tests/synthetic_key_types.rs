use std::borrow::Cow;

use multi_index_map::MultiIndexMap;

#[derive(MultiIndexMap, Debug)]
#[multi_index_derive(Debug)]
#[multi_index_synthetic(hashed_non_unique(upper: String))]
#[multi_index_synthetic(hashed_non_unique(kind: Cow<'a, str>))]
struct Borrowed<'a> {
    #[multi_index(hashed_unique)]
    id: u32,
    name: Cow<'a, str>,
    tag: String,
}

impl<'a> Borrowed<'a> {
    fn upper(&self) -> String {
        self.tag.to_uppercase()
    }

    fn kind(&self) -> Cow<'a, str> {
        self.name.clone()
    }
}

fn iter_by_upper(map: &MultiIndexBorrowedMap<'_>) -> Vec<(String, u32)> {
    let mut v: Vec<_> = map.iter_by_upper().map(|e| (e.upper(), e.id)).collect();
    v.sort();
    v
}

#[test]
fn test_string_synthetic_get_and_remove() {
    let mut map = MultiIndexBorrowedMap::default();
    map.insert(Borrowed {
        id: 1,
        name: Cow::Borrowed("a"),
        tag: "x".into(),
    });
    map.insert(Borrowed {
        id: 2,
        name: Cow::Borrowed("b"),
        tag: "X".into(),
    });
    map.insert(Borrowed {
        id: 3,
        name: Cow::Borrowed("c"),
        tag: "y".into(),
    });

    let ids: Vec<u32> = map.get_by_upper("X").map(|e| e.id).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&1) && ids.contains(&2));

    let removed = map.remove_by_upper(&"Y".to_string());
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].id, 3);
    assert_eq!(map.len(), 2);
    assert_eq!(map.get_by_upper("Y").count(), 0);
}

#[test]
fn test_string_synthetic_modify_reindexes() {
    let mut map = MultiIndexBorrowedMap::default();
    map.insert(Borrowed {
        id: 1,
        name: Cow::Borrowed("a"),
        tag: "x".into(),
    });
    map.insert(Borrowed {
        id: 2,
        name: Cow::Borrowed("b"),
        tag: "z".into(),
    });

    map.modify_by_id(&1, |e| e.tag = "q".into());

    assert_eq!(
        iter_by_upper(&map),
        vec![("Q".to_string(), 1), ("Z".to_string(), 2)]
    );
    assert_eq!(map.get_by_upper("X").count(), 0);
}

#[test]
fn test_cow_synthetic_borrowed_and_owned_lookup() {
    let mut map = MultiIndexBorrowedMap::default();
    map.insert(Borrowed {
        id: 1,
        name: Cow::Borrowed("alpha"),
        tag: "t".into(),
    });
    map.insert(Borrowed {
        id: 2,
        name: Cow::Owned("alpha".to_string()),
        tag: "t".into(),
    });
    map.insert(Borrowed {
        id: 3,
        name: Cow::Owned("beta".to_string()),
        tag: "t".into(),
    });

    let mut ids: Vec<u32> = map.get_by_kind("alpha").map(|e| e.id).collect();
    ids.sort();
    assert_eq!(ids, vec![1, 2]);
    assert_eq!(
        map.get_by_kind("beta").map(|e| e.id).collect::<Vec<_>>(),
        vec![3]
    );
    assert_eq!(map.get_by_kind("gamma").count(), 0);
}

#[test]
fn test_cow_synthetic_update_reindexes_over_unindexed_field() {
    let mut map = MultiIndexBorrowedMap::default();
    map.insert(Borrowed {
        id: 1,
        name: Cow::Borrowed("old"),
        tag: "t".into(),
    });
    map.insert(Borrowed {
        id: 2,
        name: Cow::Borrowed("keep"),
        tag: "t".into(),
    });

    let refs = map.update_by_id(&1, |name, tag| {
        *name = Cow::Owned("new".to_string());
        tag.push('!');
    });
    assert_eq!(refs.map(|e| e.tag.clone()), Some("t!".to_string()));

    assert_eq!(map.get_by_kind("old").count(), 0);
    assert_eq!(
        map.get_by_kind("new").map(|e| e.id).collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(
        map.get_by_kind("keep").map(|e| e.id).collect::<Vec<_>>(),
        vec![2]
    );
}

#[test]
fn test_cow_synthetic_remove_cleans_other_indexes() {
    let mut map = MultiIndexBorrowedMap::default();
    map.insert(Borrowed {
        id: 1,
        name: Cow::Borrowed("k"),
        tag: "u".into(),
    });
    map.insert(Borrowed {
        id: 2,
        name: Cow::Borrowed("k"),
        tag: "v".into(),
    });

    let removed = map.remove_by_id(&1);
    assert!(removed.is_some());
    assert_eq!(
        map.get_by_kind("k").map(|e| e.id).collect::<Vec<_>>(),
        vec![2]
    );
    assert_eq!(iter_by_upper(&map), vec![("V".to_string(), 2)]);
}
