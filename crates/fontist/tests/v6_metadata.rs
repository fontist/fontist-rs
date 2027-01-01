//! Formula v6 metadata public API over the schema fixtures: v4/v5 formulas
//! stay compatible and v6 per-style metadata projects to the catalog shape.

use fontist::formulas::Formula;
use fontist::metadata::{
    ColorFormat, EmbeddingRestriction, FormulaMetadata, NamedInstance, StyleMetadata,
    UnicodeCoverage, VariationAxis,
};
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

#[test]
fn v6_fixture_projects_typed_metadata() {
    let formula = Formula::from_yaml_str(&fixture("v6_example.yml")).expect("parse v6 fixture");
    assert_eq!(formula.schema_version, Some(6));
    assert!(formula.v6());
    assert!(formula.v5_compatible());

    let metadata: FormulaMetadata = formula.metadata();
    assert_eq!(metadata.schema_version, Some(6));
    assert!(metadata.v5_compatible);
    assert!(metadata.has_metadata);
    assert_eq!(metadata.styles.len(), 2);

    let style = &metadata.styles[0];
    assert_eq!(style.family_name, "V6 Example");
    assert_eq!(style.style_type, "Regular");
    assert_eq!(style.font.as_deref(), Some("V6Example-Regular.ttf"));
    assert_eq!(style.formats, ["ttf"]);
    assert!(style.variable_font);
    assert_eq!(style.variable_axes, ["wght", "opsz"]);
    assert_eq!(style.weight, Some(400));

    let StyleMetadata {
        unicode,
        opentype_features,
        color_formats,
        axes,
        named_instances,
        fs_type,
        embedding,
    } = &style.metadata;
    assert_eq!(
        unicode,
        &Some(UnicodeCoverage {
            total_codepoints: 191,
            ranges: vec!["U+0020-007E".into(), "U+00A0-00FF".into()],
            blocks: vec!["Basic Latin".into(), "Latin-1 Supplement".into()],
            scripts: vec!["Latin".into()],
        })
    );
    assert_eq!(opentype_features, &["calt", "kern", "liga"]);
    assert_eq!(color_formats, &[ColorFormat::ColrV1, ColorFormat::Cpal]);
    assert_eq!(
        axes,
        &[
            VariationAxis {
                tag: "wght".into(),
                name: Some("Weight".into()),
                min: 100.0,
                default_value: 400.0,
                max: 900.0,
            },
            VariationAxis {
                tag: "opsz".into(),
                name: Some("Optical Size".into()),
                min: 8.0,
                default_value: 14.0,
                max: 144.0,
            },
        ]
    );
    assert_eq!(
        named_instances[0],
        NamedInstance {
            name: "Regular".into(),
            postscript_name: Some("V6Example-Regular".into()),
            coordinates: [("wght".to_string(), 400.0), ("opsz".to_string(), 14.0)]
                .into_iter()
                .collect(),
        }
    );
    assert_eq!(*fs_type, Some(8));
    assert_eq!(embedding, &[EmbeddingRestriction::Editable]);

    // Collection styles report the collection filename after all_fonts.
    let collection = &metadata.styles[1];
    assert_eq!(collection.font.as_deref(), Some("V6Example.ttc"));
    assert!(!collection.variable_font);
    assert_eq!(collection.metadata.color_formats, [ColorFormat::Svg]);
    assert_eq!(collection.metadata.fs_type, Some(0));
}

#[test]
fn v4_and_v5_fixtures_stay_backward_compatible() {
    let v5 = Formula::from_yaml_str(&fixture("v5_legacy.yml")).expect("parse v5 fixture");
    assert_eq!(v5.schema_version, Some(5));
    assert!(v5.v5_compatible());
    assert!(!v5.v6());
    assert_eq!(v5.effective_schema_version(), 5);
    assert_eq!(
        v5.all_fonts()[0].styles[0].embedding,
        [EmbeddingRestriction::RestrictedLicense]
    );

    let v4 = Formula::from_yaml_str(&fixture("v4_legacy.yml")).expect("parse v4 fixture");
    assert_eq!(v4.schema_version, None);
    assert!(!v4.v5_compatible());
    assert_eq!(v4.effective_schema_version(), 4);
    assert!(!v4.metadata().has_metadata);
    assert!(v4.metadata().styles.is_empty());
}
