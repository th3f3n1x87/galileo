use galileo_kml::*;

const SAMPLE: &str = include_str!("../../../samples/sample.kml");

fn sample() -> Kml {
    parse_kml(SAMPLE).expect("sample parses")
}

#[test]
fn sample_structure() {
    let kml = sample();
    let root = &kml.root;
    assert_eq!(root.name(), "Galileo sample");
    assert_eq!(root.common().styles.len(), 5);
    let cities = root.at_path(&[0]).unwrap();
    assert_eq!(cities.name(), "Città");
    assert_eq!(cities.children().len(), 2);

    let Feature::Placemark(rome) = cities.at_path(&[0]).unwrap() else {
        panic!()
    };
    assert_eq!(rome.common.id.as_deref(), Some("rome"));
    assert!(
        rome.common
            .description
            .as_ref()
            .unwrap()
            .contains("<b>Capitale</b>")
    );
    let view = rome.common.view.as_ref().unwrap();
    assert_eq!(view.range, 12000.0);
    assert_eq!(view.altitude_mode, AltitudeMode::RelativeToSeaFloor);
    assert_eq!(
        rome.common.extended_data.as_ref().unwrap().data[0].value,
        "2873000"
    );
    let Some(Geometry::Point(p)) = &rome.geometry else {
        panic!()
    };
    assert_eq!(p.coord.lat, 41.9028);

    let Feature::Placemark(milan) = cities.at_path(&[1]).unwrap() else {
        panic!()
    };
    assert!(!milan.common.visibility);
    assert!(matches!(milan.common.time, Some(TimePrimitive::Stamp(_))));

    let Feature::Placemark(area) = root.at_path(&[2]).unwrap() else {
        panic!()
    };
    let Some(Geometry::Polygon(poly)) = &area.geometry else {
        panic!()
    };
    assert_eq!(poly.outer.len(), 5);
    assert_eq!(poly.inner.len(), 1);
    assert_eq!(poly.altitude_mode, AltitudeMode::RelativeToGround);
    assert!(area.common.extra.iter().any(|e| e.local() == "Region"));

    let Feature::Placemark(track) = root.at_path(&[4]).unwrap() else {
        panic!()
    };
    let Some(Geometry::Track { coords, .. }) = &track.geometry else {
        panic!()
    };
    assert_eq!(coords.len(), 2);

    let Feature::GroundOverlay(go) = root.at_path(&[5]).unwrap() else {
        panic!()
    };
    assert_eq!(go.lat_lon_box.unwrap().rotation, 5.0);
    assert_eq!(go.href.as_deref(), Some("files/overlay.png"));

    assert!(matches!(root.at_path(&[6]).unwrap(), Feature::Raw { .. }));
    assert_eq!(root.at_path(&[6]).unwrap().name(), "Link remoto");
}

#[test]
fn kml_roundtrip_is_lossless() {
    let a = sample();
    let text = write_kml(&a);
    let b = parse_kml(&text).expect("re-parse");
    assert_eq!(a.root, b.root);
    // And it is stable on a second pass.
    assert_eq!(text, write_kml(&b));
}

#[test]
fn kmz_roundtrip_with_resources() {
    let mut file = KmlFile::new(sample());
    file.resources.insert(
        "files/pin.png".into(),
        vec![0x89, b'P', b'N', b'G', 1, 2, 3],
    );
    file.resources
        .insert("files/overlay.png".into(), vec![9; 1000]);
    let bytes = file.to_kmz_bytes().unwrap();
    assert!(bytes.starts_with(b"PK"));
    let back = KmlFile::read_bytes(&bytes).unwrap();
    assert_eq!(back.kml.root, file.kml.root);
    assert_eq!(back.resources, file.resources);
    assert!(back.resource("./files/PIN.png").is_some());
}

#[test]
fn save_and_open_files() {
    let dir = std::env::temp_dir().join(format!("galileo-kml-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = KmlFile::new(sample());
    for name in ["out.kml", "out.kmz"] {
        let p = dir.join(name);
        file.save(&p).unwrap();
        let back = KmlFile::open(&p).unwrap();
        assert_eq!(back.kml.root, file.kml.root);
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn styles_resolve_through_stylemap() {
    let kml = sample();
    let idx = StyleIndex::build(&kml.root);
    let rome = kml.root.at_path(&[0, 0]).unwrap();
    let s = idx.resolve(rome.common(), false);
    assert_eq!(s.icon_color, Color::rgba(255, 255, 0, 255));
    assert_eq!(s.icon_href.as_deref(), Some("files/pin.png"));
    assert!((s.icon_scale - 1.1).abs() < 1e-6);
    assert!((idx.resolve(rome.common(), true).icon_scale - 1.3).abs() < 1e-6);
    let area = kml.root.at_path(&[2]).unwrap();
    let s = idx.resolve(area.common(), false);
    assert_eq!(s.poly_color.a, 0x7f);
}

#[test]
fn utf16_and_bare_feature() {
    let src = "<Placemark><name>x</name><Point><coordinates>1,2</coordinates></Point></Placemark>";
    let mut bytes = vec![0xFF, 0xFE];
    for u in src.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let f = KmlFile::read_bytes(&bytes).unwrap();
    assert_eq!(f.kml.root.name(), "x");
}

#[test]
fn colors() {
    let c = Color::from_kml("7f00ff00").unwrap();
    assert_eq!(c, Color::rgba(0, 255, 0, 0x7f));
    assert_eq!(c.to_kml(), "7f00ff00");
}
