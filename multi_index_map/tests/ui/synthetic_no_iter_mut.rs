use multi_index_map::MultiIndexMap;

#[derive(MultiIndexMap)]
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

fn main() {
    let mut map = MultiIndexElementMap::default();
    let _ = map.iter_mut();
}
