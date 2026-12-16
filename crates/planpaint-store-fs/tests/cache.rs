use planpaint_application::RenderCache;
use planpaint_domain::{
    Layout, PageGeometry, RenderIdentity, RenderProfile, Rotation, Sha256, UserRect,
};
use planpaint_raster::Gray8;
use planpaint_store_fs::{Error, FsRenderCache, cache_key};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn identity() -> RenderIdentity {
    let rect = UserRect::from_corners([0.0, 0.0, 3.0, 2.0]).unwrap();
    let geometry = PageGeometry::new(rect, None, Rotation::R0, 1.0).unwrap();
    let profile = RenderProfile::new(72.0, Layout::Tiled { core: 2 }).unwrap();
    RenderIdentity::new("fake".into(), Sha256([0; 32]), 0, geometry, profile).unwrap()
}

fn scratch(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "planpaint-cache-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir(&root).unwrap();
    root
}

#[test]
fn canonical_key_v1_known_vector() {
    // Independently encoded as little-endian numeric fields.
    let key = identity();
    assert_eq!(key.canonical_bytes().len(), 263);
    assert_eq!(
        cache_key(&key),
        "16866fbac38c655bb2ad27967e195f8aa59f654f71ece0493de4e61836725a70"
    );
}

#[test]
fn round_trip_replace_and_recreate_deleted_cache() {
    let root = scratch("roundtrip");
    let mut cache = FsRenderCache::new(&root);
    let key = identity();
    let image = Gray8::new(3, 2, vec![0, 1, 2, 3, 4, 255]).unwrap();
    let dir = root.join("cache").join("renders");
    let path = dir.join(format!("{}.gray8", cache_key(&key)));

    assert_eq!(cache.get(&key).unwrap(), None);
    cache.put(&key, &image).unwrap();

    assert_eq!(
        fs::read(&path).unwrap(),
        b"PPG8\x03\x00\x00\x00\x02\x00\x00\x00\x00\x01\x02\x03\x04\xff"
    );

    let reopened = FsRenderCache::new(&root);
    assert_eq!(reopened.get(&key).unwrap(), Some(image.clone()));

    let replacement = Gray8::filled(3, 2, 42).unwrap();
    cache.put(&key, &replacement).unwrap();
    assert_eq!(cache.get(&key).unwrap(), Some(replacement));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);

    let wrong = Gray8::filled(2, 3, 0).unwrap();
    assert!(matches!(
        cache.put(&key, &wrong),
        Err(Error::InvalidCacheImage)
    ));

    fs::remove_dir_all(root.join("cache")).unwrap();
    assert_eq!(cache.get(&key).unwrap(), None);
    cache.put(&key, &image).unwrap();
    assert_eq!(cache.get(&key).unwrap(), Some(image));

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn malformed_entries_are_removed_and_become_misses() {
    let root = scratch("corrupt");
    let mut cache = FsRenderCache::new(&root);
    let key = identity();
    let image = Gray8::filled(3, 2, 42).unwrap();
    cache.put(&key, &image).unwrap();

    let path = root
        .join("cache")
        .join("renders")
        .join(format!("{}.gray8", cache_key(&key)));

    let valid = fs::read(&path).unwrap();
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';

    let mut huge = valid.clone();
    huge[4..12].fill(255);

    let mut zero = valid.clone();
    zero[4..8].fill(0);

    // Same number of pixels, wrong dimensions.
    let mut swapped = valid.clone();
    swapped[4..8].copy_from_slice(&2u32.to_le_bytes());
    swapped[8..12].copy_from_slice(&3u32.to_le_bytes());

    let mut trailing = valid.clone();
    trailing.push(0);

    for bytes in [
        Vec::new(),
        b"PPG8".to_vec(),
        valid[..11].to_vec(),
        valid[..valid.len() - 1].to_vec(),
        bad_magic,
        huge,
        zero,
        swapped,
        trailing,
    ] {
        fs::write(&path, bytes).unwrap();
        assert_eq!(cache.get(&key).unwrap(), None);
        assert!(!path.exists());
    }

    cache.put(&key, &image).unwrap();
    assert_eq!(cache.get(&key).unwrap(), Some(image));
    fs::remove_dir_all(root).unwrap();
}
