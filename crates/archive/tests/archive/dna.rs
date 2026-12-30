use archive::{homogenize_dna, is_valid_dna};

const SCRIPT: &str = r#"
ruler_designer_1={
	type=male
	genes={
		hair_color={ 10 240 12 238 }
		gene_age={ "old_1" 80 "old {2}" 40 }
	}
}
"#;

#[test]
fn scripts_with_genes_are_dna() {
    assert!(is_valid_dna(SCRIPT));
    assert!(is_valid_dna(&format!("\u{feff}{SCRIPT}")));
    assert!(is_valid_dna("a.b-c = { genes = { face_detail_x = { } } }"));
    for (before, after) in [
        ("genes=", "jeans="),
        ("genes=", "my_genes="),
        ("ruler_designer_1=", "ruler designer="),
        ("ruler_designer_1=", "="),
        ("type=male", "type=male }"),
        ("type=male", "type={ male"),
        ("\"old {2}\"", "old {2"),
    ] {
        assert!(
            !is_valid_dna(&SCRIPT.replace(before, after)),
            "{before} -> {after}"
        );
    }
    let without_genes = SCRIPT
        .replace("hair_color", "hair")
        .replace("gene_age", "gene_");
    assert!(!is_valid_dna(&without_genes));
    assert!(!is_valid_dna(&format!("{SCRIPT}{}", " ".repeat(1_000_000))));
}

#[test]
fn long_base64_is_dna() {
    let base64 = "QUFB".repeat(27);
    for valid in [
        base64.clone(),
        format!(" {}\r\n{} ", &base64[..60], &base64[60..]),
        "A".repeat(80),
        // The padding may be missing.
        format!("{}QQ==", "A".repeat(80)),
        format!("{}QQ", "A".repeat(80)),
        format!("{}QUE=", "A".repeat(80)),
        format!("{}QUE", "A".repeat(80)),
        format!("{}Q+/Q", "A".repeat(80)),
    ] {
        assert!(is_valid_dna(&valid), "{valid}");
    }
    for invalid in [
        String::new(),
        "A".repeat(76),
        "A".repeat(81),
        format!("{}=", "A".repeat(80)),
        format!("{}==", "A".repeat(80)),
        format!("{}===", "A".repeat(81)),
        format!("{}=A", "A".repeat(82)),
        format!("{}-_==", "A".repeat(80)),
        "Just a long English sentence that somebody copied, which is certainly not DNA at all."
            .into(),
    ] {
        assert!(!is_valid_dna(&invalid), "{invalid}");
    }
}

#[test]
fn homogenizing_copies_the_first_allele() {
    for (dna, expected) in [
        (
            r#"gene_age={ "old_1" 80 "old_2" 40 }"#,
            r#"gene_age={ "old_1" 80 "old_1" 80 }"#,
        ),
        (
            "hair_color = {10 240 12 238}",
            "hair_color = {10 240 10 240 }",
        ),
        (
            "a={ 1 2 3 4 }\n\tb={\n\"x y\"  5\t\"z\" 6}c",
            "a={ 1 2 1 2 }\n\tb={\n\"x y\" 5 \"x y\" 5 }c",
        ),
        ("genes={ é a={ 1 2 3 4 } }", "genes={ é a={ 1 2 1 2 } }"),
    ] {
        assert_eq!(homogenize_dna(dna), expected);
    }
    for unchanged in [
        "",
        "genes={ }",
        "a={ 1 2 3 }",
        "a={ 1 2 3 4 5 }",
        "a={ x 1 y 2 }",
        "={ 1 2 3 4 }",
        r#"a={ "" 1 "" 2 }"#,
    ] {
        assert_eq!(homogenize_dna(unchanged), unchanged);
    }
}
