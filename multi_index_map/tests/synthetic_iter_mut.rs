use multi_index_map::MultiIndexMap;

#[derive(MultiIndexMap, Debug)]
#[multi_index_synthetic(hashed_non_unique(bucket: u32))]
struct Element {
    #[multi_index(hashed_unique)]
    id: u32,
    score: u32,
}

impl Element {
    const fn bucket(&self) -> u32 {
        self.score / 10
    }
}

#[test]
fn iter_is_still_available_with_synthetic_indexes() {
    let mut map = MultiIndexElementMap::default();
    map.insert(Element { id: 1, score: 15 });
    map.insert(Element { id: 2, score: 25 });

    let total: u32 = map.iter().map(|(_, e)| e.score).sum();
    assert_eq!(total, 40);
    assert_eq!(
        map.get_by_bucket(&1).map(|e| e.id).collect::<Vec<_>>(),
        vec![1]
    );
}

#[test]
fn synthetic_compile_fail_for_iter_mut() {
    let tests = trybuild::TestCases::new();
    tests.compile_fail("tests/ui/synthetic_no_iter_mut.rs");
}
