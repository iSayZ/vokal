use vokal::dictionary::{Dictionary, Rule};

#[test]
fn normalized_removes_empty_and_duplicates() {
    let d = Dictionary {
        vocabulary: vec![
            " Relansy ".into(),
            "relansy".into(),
            "".into(),
            "Supabase".into(),
        ],
        replacements: vec![
            Rule {
                from: " relancie ".into(),
                to: "Relansy".into(),
            },
            Rule {
                from: "  ".into(),
                to: "x".into(),
            },
        ],
    }
    .normalized();
    assert_eq!(d.vocabulary, vec!["Relansy", "Supabase"]);
    assert_eq!(
        d.replacements,
        vec![Rule {
            from: "relancie".into(),
            to: "Relansy".into()
        }]
    );
}

#[test]
fn toml_roundtrip_with_comments() {
    let src = r#"
# commentaire
vocabulary = ["Vokal"]

[[replacements]]
from = "point com"
to = ".com"
"#;
    let d: Dictionary = toml::from_str(src).unwrap();
    assert_eq!(d.vocabulary, vec!["Vokal"]);
    assert_eq!(
        d.pairs(),
        vec![("point com".to_string(), ".com".to_string())]
    );
    let back: Dictionary = toml::from_str(&toml::to_string_pretty(&d).unwrap()).unwrap();
    assert_eq!(back, d);
}
