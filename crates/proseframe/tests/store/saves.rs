use proseframe::adapter::store::{Kind, Store};
use proseframe::store::Cursor;
use proseframe::store::testing::Replicas;
use proseframe::store::testing::layout;

pub(crate) fn a_field_text_survives_a_save_and_a_load_with_its_ids_and_cursors(
    mut store: Box<dyn Store>,
    load: fn(&[u8]) -> Box<dyn Store>,
) {
    let l = layout(store.as_mut());
    let side = store.put_object(&l.objects, "card:1", Kind::Map).unwrap();
    let field = store.text_object_create(&side, "label").unwrap();
    store.text_object_splice(&field, 0, 0, "héllo 🌍").unwrap();
    store.text_object_splice(&field, 1, 1, "e").unwrap();
    store.text_object_splice(&field, 7, 0, " world").unwrap();
    let ids = store.text_object_ids(&field, 0..usize::MAX);
    let cursor = Cursor::after(&ids[8]);
    let mut loaded = load(&store.save().unwrap());
    assert_eq!(loaded.text_object_read(&field).unwrap(), "hello 🌍 world");
    assert_eq!(loaded.text_object_ids(&field, 0..usize::MAX), ids);
    assert_eq!(loaded.text_object_position(&field, &cursor), Ok(8));
    let mut peer = loaded.fork().unwrap();
    peer.text_object_splice(&field, 0, 0, "🌍 ").unwrap();
    peer.commit();
    loaded.merge(peer.as_mut()).unwrap();
    assert_eq!(loaded.text_object_position(&field, &cursor), Ok(10));
    let mut reloaded = load(&loaded.save().unwrap());
    assert_eq!(reloaded.text_object_position(&field, &cursor), Ok(10));
    reloaded.text_object_splice(&field, 10, 1, "").unwrap();
    assert_eq!(
        reloaded.text_object_read(&field).unwrap(),
        "🌍 hello 🌍 orld"
    );
    assert_eq!(
        reloaded.text_object_position(&field, &cursor),
        Ok(10),
        "the next survivor"
    );
}

pub(crate) fn the_deepest_object_a_store_writes_survives_a_save_and_a_load(
    mut store: Box<dyn Store>,
    load: fn(&[u8]) -> Box<dyn Store>,
) {
    let l = layout(store.as_mut());
    let mut at = l.objects.clone();
    while let Ok(next) = store.put_object(&at, "in", Kind::Map) {
        at = next;
    }
    let loaded = load(&store.save().unwrap());
    assert!(loaded.hydrate(&l.objects).is_ok());
}

pub(crate) fn unhex(parts: &[&str]) -> Vec<u8> {
    let s: String = parts.concat();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
