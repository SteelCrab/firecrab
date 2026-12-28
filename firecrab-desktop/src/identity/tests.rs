use super::*;
use crate::host::{Snapshot, VmState};
use crate::mock::vm;
use crate::settings::{Settings, Store};
use std::fs;

#[test]
fn defaults_follow_the_image_and_only_known_names_can_replace_them() {
    let vm = vm("abc", "dev", "ubuntu-26.04", VmState::Running);
    assert_eq!(Target::sandbox(&vm).default, Art::Logo("ubuntu"));
    assert_eq!(
        Target::container("abc", "web", "nginx:1.29").default,
        Art::Logo("nginx")
    );
    assert_eq!(
        Target::container("abc", "web", "example.test/x:v2").default,
        Art::Line("box")
    );
    assert_eq!(
        Target::container("abc", "server", "rockylinux/rockylinux:9").default,
        Art::Logo("rocky")
    );
    assert_eq!(Target::network("office").default, Art::Line("globe"));
    for bad in [
        "",
        "logo:what",
        "line:unknown",
        "line:nginx",
        "png:../../x",
        "other:shield",
    ] {
        assert!(Art::named(bad).is_none());
    }
}

#[test]
fn an_old_file_and_two_views_keep_each_others_choices_and_unrelated_fields() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    fs::write(&file, r#"{"guided":true,"tips":false,"future":7}"#).unwrap();
    let mut first = Store::at(file.clone());
    let mut second = Store::at(file.clone());
    let mut dev = vm("a", "dev", "ubuntu", VmState::Running);
    let net = Target::network("net");
    let web = Target::container("a", "web", "nginx:1");
    first
        .set_icon(&Target::sandbox(&dev), Some(Art::Line("shield")))
        .unwrap();
    second.set_icon(&net, Some(Art::Logo("postgres"))).unwrap();
    second.set_icon(&web, Some(Art::Logo("redis"))).unwrap();
    first.refresh();
    second.refresh();
    dev.name = "renamed".into();
    let rebuilt = Target::container("a", "web", "nginx:2");
    for view in [&first, &second] {
        assert_eq!(
            view.icons().get(&Target::sandbox(&dev)),
            Art::Line("shield")
        );
        assert_eq!(view.icons().get(&rebuilt), Art::Logo("redis"));
        assert_eq!(view.icons().get(&net), Art::Logo("postgres"));
    }
    let settings: Settings = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(settings.guided && !settings.tips);
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(json["future"], 7);
    assert_eq!(json["icons"]["vm:a"], "line:shield");
    assert_eq!(json["icons"]["container:a/web"], "logo:redis");
    first.forget_icons("a").unwrap();
    second.refresh();
    assert_eq!(
        second.icons().get(&Target::sandbox(&dev)),
        Art::Logo("ubuntu")
    );
    assert_eq!(second.icons().get(&web), Art::Logo("nginx"));
    assert_eq!(second.icons().get(&net), Art::Logo("postgres"));
}

#[test]
fn changing_hosts_and_back_keeps_both_sets_of_choices_and_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    fs::write(&file, r#"{"guided":true,"tips":false}"#).unwrap();
    let mut store = Store::at(file.clone());
    let host = |id| Snapshot {
        vms: vec![vm(id, "dev", "debian", VmState::Running)],
        ..Snapshot::default()
    };
    let (a, b) = (host("a"), host("ab"));
    let picture = Art::png(&sample(6, 7)).unwrap();
    let path = dir
        .path()
        .join("icons")
        .join(format!("{}.png", &picture.value()[4..]));
    for s in [&a, &b] {
        let dev = &s.vms[0];
        store
            .set_icon(&Target::sandbox(dev), Some(Art::Line("bolt")))
            .unwrap();
        store
            .set_icon(
                &Target::container(&dev.id, "db", "redis"),
                Some(picture.clone()),
            )
            .unwrap();
    }
    let mut hints = crate::hints::Hints::new(store);
    for snapshot in [&a, &b, &a] {
        hints.read(snapshot);
        assert_eq!(hints.icons().values().len(), 4);
        assert!(path.exists());
    }
    let mut reopened = Store::at(file);
    assert_eq!(reopened.icons().values(), hints.icons().values());
    reopened.forget_icons("a").unwrap();
    assert!(path.exists());
    assert_eq!(reopened.icons().chosen("container:ab/db"), Some(&picture));
    reopened.forget_icons("ab").unwrap();
    assert!(!path.exists());
}

#[test]
fn automatic_icon_cleanup_leaves_broken_settings_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    fs::write(&file, r#"{"icons":{"vm:x":"line:bolt"}}"#).unwrap();
    let mut store = Store::at(file.clone());
    fs::write(&file, b"{broken").unwrap();
    store.forget_icons("x").unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"{broken");
    assert!(!dir.path().join("settings.json.bak").exists());
}

#[test]
fn known_containers_use_the_same_image_on_the_page_and_in_the_picker() {
    for image in images::all() {
        let key = container_logo(image.reference).unwrap();
        assert_eq!(
            Target::container("a", "dev", image.reference).default,
            Art::Logo(key),
            "{}",
            image.reference
        );
        assert_eq!(images::logo(key), images::logo(image.logo));
        assert!(Art::named(&format!("logo:{key}")).is_some());
    }
}

#[test]
fn a_local_image_named_like_a_palette_tile_still_gets_the_box() {
    for name in ["app", "web", "tool", "database", "language", "linux"] {
        for image in [
            name.to_owned(),
            format!("{name}:latest"),
            format!("{name}@sha256:abcd"),
        ] {
            assert_eq!(
                Target::container("a", "dev", &image).default,
                Art::Line("box"),
                "{image}"
            );
        }
    }
}

fn sample(width: u32, height: u32) -> Vec<u8> {
    let mut data = vec![];
    let mut encoder = png::Encoder::new(&mut data, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .add_text_chunk("Author".into(), "discarded".into())
        .unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&vec![255; (width * height * 4) as usize])
        .unwrap();
    drop(writer);
    data
}

#[test]
fn a_picture_must_be_a_complete_png_within_both_limits() {
    for bytes in [
        vec![0; MAX_BYTES + 1],
        b"not a PNG".to_vec(),
        sample(2049, 1),
        sample(1, 2049),
    ] {
        assert!(Art::png(&bytes).is_err());
    }
    let mut bytes = sample(2048, 4);
    assert!(Art::png(&bytes).is_ok());
    bytes.truncate(bytes.len() - 11);
    assert!(Art::png(&bytes).is_err());
    let mut bytes = sample(2, 2);
    bytes[30] ^= 1;
    assert!(Art::png(&bytes).is_err());
}

#[test]
fn the_last_reference_removes_a_private_picture_written_without_the_name_or_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::at(dir.path().join("settings.json"));
    let input = dir.path().join("한 글 & ' ; 🦀.PNG");
    fs::write(&input, sample(512, 300)).unwrap();
    let art = Art::file(&input).unwrap();
    let name = art.value();
    let target = Target::network("net");
    let other = Target::container("a", "cache", "redis");
    for key in [&target, &other] {
        store.set_icon(key, Some(art.clone())).unwrap();
    }
    let path = dir.path().join("icons").join(format!("{}.png", &name[4..]));
    let bytes = fs::read(&path).unwrap();
    assert_eq!(name, format!("png:{:x}", sha2::Sha256::digest(&bytes)));
    assert!(!bytes.windows(9).any(|s| s == b"discarded"));
    let image = resvg::tiny_skia::Pixmap::decode_png(&bytes).unwrap();
    assert_eq!((image.width(), image.height()), (256, 256));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    store.set_icon(&target, None).unwrap();
    assert!(path.exists());
    store.set_icon(&other, None).unwrap();
    assert!(!path.exists() && input.exists());
}

#[test]
fn a_missing_picture_or_a_value_from_a_future_version_shows_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    fs::write(&file,serde_json::json!({"icons":{"net:n":format!("png:{}","a".repeat(64)),"vm:x":"logo:future","net:bad":22,"net:ok":"line:bolt"}}).to_string()).unwrap();
    let store = Store::at(file);
    let x = vm("x", "test", "debian", VmState::Running);
    assert_eq!(store.icons().get(&Target::sandbox(&x)), Art::Logo("debian"));
    assert_eq!(store.icons().get(&Target::network("n")), Art::Line("globe"));
    assert_eq!(store.icons().get(&Target::network("ok")), Art::Line("bolt"));
}

#[test]
fn every_tile_is_unique_and_has_contrast_on_the_page_card_and_selected_row() {
    let target = Target::network("lab");
    let (tiles, divider) = target.tiles();
    assert_eq!(tiles[0], Art::Line("globe"));
    assert_eq!(divider, 7);
    for (i, art) in tiles.iter().enumerate() {
        assert!(!tiles[..i].contains(art));
        assert_eq!(Art::named(&art.value()).as_ref(), Some(art));
        for ground in [0xffffff, 0x1d1c19, 0x24231f, 0x3a382f, 0xe6e4dc] {
            let a = crate::images::luminance(art.color(ground)) + 0.05;
            let b = crate::images::luminance(ground) + 0.05;
            assert!(a.max(b) / a.min(b) >= 3., "{art:?}");
        }
    }
    let logos: serde_json::Value =
        serde_json::from_str(include_str!("../images/logos.json")).unwrap();
    for key in logos.as_object().unwrap().keys() {
        assert!(tiles.contains(&Art::named(&format!("logo:{key}")).unwrap()));
    }
}

#[test]
fn deleting_a_sandbox_also_forgets_unavailable_icons() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    fs::write(&file,serde_json::json!({"icons":{"container:x/db":format!("png:{}","a".repeat(64)),"vm:x":"logo:future","net:keep":"line:bolt"}}).to_string()).unwrap();
    let mut store = Store::at(file.clone());
    store.forget_icons("x").unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(json["icons"], serde_json::json!({"net:keep":"line:bolt"}));
}

#[cfg(feature = "window")]
#[test]
fn refreshing_the_same_picture_reuses_its_registered_images() {
    let png = sample(4, 4);
    let image = |on| {
        let Art::Png(pic) = Art::png(&png).unwrap() else {
            panic!()
        };
        pic.image(on).unwrap()
    };
    assert_eq!(image(true), image(true));
    assert_eq!(image(false), image(false));
    assert_ne!(image(true), image(false));
}

#[test]
fn neutral_logos_use_the_same_ink_as_their_ground() {
    for dark in [false, true] {
        let ink = crate::images::ink(dark);
        let ground = if dark { 0x24231e } else { 0xf5f4f0 };
        for name in [
            "rust",
            "deno",
            "bun",
            "ghost",
            "kafka",
            "vaultwarden",
            "linux",
        ] {
            assert_eq!(crate::images::color(name, dark), ink, "{name}");
            assert_eq!(Art::Logo(name).color(ground), ink, "{name}");
        }
        assert_eq!(crate::distro::Distro::of("custom").color(dark), ink);
        assert_ne!(Art::Logo("ubuntu").color(ground), ink);
    }
}
