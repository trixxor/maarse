//! `region_vectors.json` holds region names with their IDs. The Kotlin and JS
//! `regionId` implementations are tested against the same file.

use maarse_core::region::region_id;

#[test]
fn region_id_matches_the_shared_vectors() {
    let text = include_str!("region_vectors.json");
    // Minimal reading, so the core needs no JSON dependency: every vector is
    // `{ "name": "...", "id": N }`.
    let mut checked = 0;
    for part in text.split("\"name\":").skip(1) {
        let name = part.split('"').nth(1).expect("name");
        let id: u16 = part
            .split("\"id\":")
            .nth(1)
            .expect("id")
            .split(['}', ','])
            .next()
            .unwrap()
            .trim()
            .parse()
            .expect("id is a number");
        assert_eq!(region_id(name), id, "region_id({name:?})");
        checked += 1;
    }
    assert_eq!(checked, 8, "the file lost or gained a vector");
}
