//! CK3's DNA as text, and as the four bytes for each gene that the running game keeps.
//!
//! The bytes are positional. They only have a meaning together with the genes of the installation
//! that uses them, so text is what an archive should keep.

use std::collections::HashMap;
use std::fmt::Write;

use crate::error::dna_error;
use crate::genes::{Gene, GeneCatalog, MAX_GENES};

const MAX_TEXT: usize = 1_000_000;
const MAX_NAME: usize = 120;
const MIN_GENES: usize = 20;

/// The genes of a persistent DNA text by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistentDna {
    genes: HashMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Color([u8; 4]),
    /// A template and its strength, once from each parent.
    Templates([(String, u8); 2]),
}

/// Reads the text that CK3's ruler designer copies. Errors are messages for the user.
pub fn parse_persistent(text: &str) -> Result<PersistentDna, String> {
    if text.trim().is_empty() || text.len() > MAX_TEXT {
        return Err(dna_error("the persistent DNA is empty or too large."));
    }
    let text = without_comments(text);
    let start = find_genes(&text).ok_or_else(|| dna_error("the genes block is missing."))?;
    let (mut rest, _) = split_block(&text[start..])
        .map_err(|problem| dna_error(format_args!("the genes block is {problem}.")))?;
    let mut genes = HashMap::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if !rest.starts_with(|letter: char| letter.is_ascii_alphabetic()) {
            return Err(dna_error("the genes block contains an invalid property."));
        }
        let length = rest
            .bytes()
            .take(MAX_NAME)
            .take_while(|byte| is_word(*byte))
            .count();
        let (name, value) = rest.split_at(length);
        let name = name.to_ascii_lowercase();
        let refuse = |problem: &str| dna_error(format_args!("{name} {problem}."));
        let value = value.trim_start().strip_prefix('=');
        let value = value
            .ok_or_else(|| refuse("has no gene value"))?
            .trim_start();
        let value = value
            .strip_prefix('{')
            .ok_or_else(|| refuse("is not a gene block"))?;
        let (value, after) =
            split_block(value).map_err(|_| refuse("has an unclosed gene block"))?;
        let value = parse_value(value).map_err(refuse)?;
        if genes.contains_key(&name) {
            return Err(refuse("occurs more than once"));
        }
        if genes.len() == MAX_GENES {
            return Err(dna_error("the DNA contains too many genes."));
        }
        genes.insert(name, value);
        rest = after;
    }
    if genes.len() < MIN_GENES {
        return Err(dna_error(
            "the persistent DNA has fewer than 20 valid genes.",
        ));
    }
    Ok(PersistentDna { genes })
}

/// Reads the shorter form of DNA. The result has four bytes for each gene but no names, so it is
/// only right for the game version and mods that it comes from.
pub fn decode_base64(text: &str) -> Result<Vec<u8>, String> {
    if text.len() > MAX_TEXT {
        return Err(dna_error("the Base64 DNA is empty or too large."));
    }
    let compact: String = text
        .chars()
        .filter(|letter| !letter.is_whitespace())
        .collect();
    let digits = compact.trim_end_matches('=');
    let padding = compact.len() - digits.len();
    let is_complete =
        compact.len() >= 80 && compact.len() % 4 != 1 && digits.len() % 4 != 1 && padding <= 2;
    let digits: Option<Vec<u32>> = digits.bytes().map(base64_digit).collect();
    let digits = digits
        .filter(|_| is_complete)
        .ok_or_else(|| dna_error("the Base64 DNA is invalid or incomplete."))?;
    let mut raw = Vec::with_capacity(digits.len() / 4 * 3);
    for group in digits.chunks(4) {
        let bits = group.iter().fold(0, |bits, digit| bits << 6 | digit);
        let bytes = (bits << (6 * (4 - group.len()))).to_be_bytes();
        raw.extend(&bytes[1..group.len()]);
    }
    if !(MIN_GENES * 4..=MAX_GENES * 4).contains(&raw.len()) || raw.len() % 4 != 0 {
        let problem = "the Base64 DNA must contain complete four-byte gene entries.";
        return Err(dna_error(problem));
    }
    Ok(raw)
}

fn base64_digit(byte: u8) -> Option<u32> {
    Some(u32::from(match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    }))
}

/// Whether the DNA of an archived character can be applied to a character in the game, which takes
/// a `genes={` block with at least 20 valid genes. Base64 is not enough, because its genes have no
/// names.
pub fn is_applicable_record(dna: &str) -> bool {
    parse_persistent(dna).is_ok()
}

/// Converts either form of DNA into the bytes of this installation. `current` are the bytes that
/// the character has now.
pub(crate) fn to_raw(text: &str, catalog: &GeneCatalog, current: &[u8]) -> Result<Vec<u8>, String> {
    if find_genes(text).is_some() {
        persistent_to_raw(&parse_persistent(text)?, catalog, current)
    } else {
        base64_to_raw(text, catalog)
    }
}

fn persistent_to_raw(
    dna: &PersistentDna,
    catalog: &GeneCatalog,
    current: &[u8],
) -> Result<Vec<u8>, String> {
    if current.len() != catalog.genes.len() * 4 {
        let problem =
            "the selected character’s current DNA has the wrong length. No DNA was changed.";
        return Err(dna_error(problem));
    }
    let mut raw = Vec::with_capacity(current.len());
    for (gene, current) in catalog.genes.iter().zip(current.as_chunks().0) {
        raw.extend(match dna.genes.get(&gene.name) {
            /* CK3's portrait editor reads persistent DNA by gene name and does not require exactly
            the genes of the installation. Be equally tolerant: names that the installation does not
            know are ignored, and a missing gene keeps the character's own values instead of an
            invented default. */
            None => *current,
            Some(Value::Color(values)) if gene.is_color => *values,
            Some(Value::Templates([first, second])) if !gene.is_color => [
                find_template(gene, &first.0, current[0])?,
                first.1,
                find_template(gene, &second.0, current[2])?,
                second.1,
            ],
            Some(_) => {
                let problem = "has the wrong gene representation.";
                return Err(dna_error(format_args!("{} {problem}", gene.name)));
            }
        });
    }
    Ok(raw)
}

/// Older saves and AGOT releases can contain empty or retired template names. Resolve only choices
/// that are clear in the active files. Otherwise keep the character's current template instead of
/// guessing a different face or dragon; the archived strength still applies.
fn find_template(gene: &Gene, name: &str, current: u8) -> Result<u8, String> {
    let named_like_gene = gene.name.strip_prefix("gene_").unwrap_or(&gene.name);
    gene.template_index(name)
        .or_else(|| gene.only_template())
        .or_else(|| gene.template_index(named_like_gene))
        .or_else(|| gene.template_name(current).map(|_| current))
        .ok_or_else(|| {
            let problem = "in this installation. No DNA was changed.";
            dna_error(format_args!(
                "{} has no template named “{name}” {problem}",
                gene.name
            ))
        })
}

fn base64_to_raw(text: &str, catalog: &GeneCatalog) -> Result<Vec<u8>, String> {
    let raw = decode_base64(text)?;
    let (genes, required) = (raw.len() / 4, catalog.genes.len());
    if genes != required {
        return Err(dna_error(format_args!(
            "the Base64 DNA contains {genes} genes, but this installation requires {required}. No DNA was changed."
        )));
    }
    for (gene, [first, _, second, _]) in catalog.genes.iter().zip(raw.as_chunks().0) {
        let known = |index: &u8| gene.is_color || gene.template_name(*index).is_some();
        if !known(first) || !known(second) {
            return Err(dna_error(format_args!(
                "{} uses a template index that this installation does not define. No DNA was changed.",
                gene.name
            )));
        }
    }
    Ok(raw)
}

/// Converts the bytes of a character into persistent DNA.
pub(crate) fn to_persistent(raw: &[u8], catalog: &GeneCatalog) -> Result<String, String> {
    let size = catalog.genes.len() * 4;
    if raw.len() != size {
        return Err(dna_error(format_args!(
            "the raw array must contain exactly {size} bytes for this installation."
        )));
    }
    let mut text = String::from("ruler_designer_live={\n\tgenes={\n");
    for (gene, [a, b, c, d]) in catalog.genes.iter().zip(raw.as_chunks().0) {
        let name = &gene.name;
        let _ = if gene.is_color {
            writeln!(text, "\t\t{name}={{ {a} {b} {c} {d} }}")
        } else {
            let templates = (gene.template_name(*a), gene.template_name(*c));
            let (Some(first), Some(second)) = templates else {
                let problem = "uses an unknown template index. The live DNA was not imported.";
                return Err(dna_error(format_args!("{name} {problem}")));
            };
            writeln!(text, "\t\t{name}={{ \"{first}\" {b} \"{second}\" {d} }}")
        };
    }
    text.push_str("\t}\n}");
    Ok(text)
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Where the content of the first `genes={` block starts.
fn find_genes(text: &str) -> Option<usize> {
    text.match_indices("genes").find_map(|(at, word)| {
        let after = text[at + word.len()..].trim_start().strip_prefix('=')?;
        let content = after.trim_start().strip_prefix('{')?;
        let starts_word = !text[..at].bytes().next_back().is_some_and(is_word);
        starts_word.then_some(text.len() - content.len())
    })
}

fn without_comments(text: &str) -> String {
    let mut quoted = false;
    let mut comment = false;
    let is_kept = |letter: &char| {
        match *letter {
            '\n' | '\r' => comment = false,
            '"' if !comment => quoted = !quoted,
            '#' if !quoted => comment = true,
            _ => {}
        }
        !comment
    };
    text.chars().filter(is_kept).collect()
}

/// Splits the text behind an opening brace at the brace that closes it.
fn split_block(text: &str) -> Result<(&str, &str), &'static str> {
    let mut depth = 1;
    let mut quoted = false;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b'{' if !quoted && depth == 64 => {
                return Err("nested too deeply (maximum 64 levels)");
            }
            b'{' if !quoted => depth += 1,
            b'}' if !quoted && depth == 1 => return Ok((&text[..at], &text[at + 1..])),
            b'}' if !quoted => depth -= 1,
            _ => {}
        }
    }
    Err("not closed")
}

fn parse_value(mut text: &str) -> Result<Value, &'static str> {
    const WRONG_COUNT: &str = "must have exactly four gene values";
    if text.contains(['{', '}']) {
        return Err(WRONG_COUNT);
    }
    let mut parts = Vec::new();
    while !text.trim_start().is_empty() {
        let (part, rest) = split_part(text.trim_start());
        parts.push(part);
        text = rest;
    }
    match *parts {
        [
            Part::Number(a),
            Part::Number(b),
            Part::Number(c),
            Part::Number(d),
        ] => Ok(Value::Color([a, b, c, d])),
        [
            Part::Template(first),
            Part::Number(a),
            Part::Template(second),
            Part::Number(b),
        ] => Ok(Value::Templates([
            (first.to_owned(), a),
            (second.to_owned(), b),
        ])),
        [_, _, _, _] if parts.iter().any(|part| matches!(part, Part::Invalid)) => {
            Err("contains an invalid value")
        }
        [_, _, _, _] => Err("is neither a color nor a template gene"),
        _ => Err(WRONG_COUNT),
    }
}

enum Part<'a> {
    Template(&'a str),
    Number(u8),
    Invalid,
}

/// Splits off one value. Spaces between values are not required.
fn split_part(text: &str) -> (Part<'_>, &str) {
    if let Some((name, rest)) = text.strip_prefix('"').and_then(|text| text.split_once('"'))
        && name.chars().count() <= MAX_NAME
        && !name.contains(['\r', '\n'])
    {
        return (Part::Template(name), rest);
    }
    let count_digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let digits_at = usize::from(text.starts_with('-'));
    let mut length = digits_at + count_digits(&text[digits_at..]);
    if length == digits_at {
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        return (Part::Invalid, &text[end..]);
    }
    if let Some(fraction) = text[length..].strip_prefix('.')
        && count_digits(fraction) > 0
    {
        length += 1 + count_digits(fraction);
    }
    let (number, rest) = text.split_at(length);
    let is_byte = |number: &f64| number.fract() == 0.0 && (0.0..=255.0).contains(number);
    let byte = number
        .parse()
        .ok()
        .filter(is_byte)
        .map(|number| Part::Number(number as u8));
    (byte.unwrap_or(Part::Invalid), rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::{RUNNING, encode_base64};

    /// Three colors, 20 shapes and an accessory. The newer version has two shapes in another order
    /// and gives their templates other numbers.
    fn catalog(is_newer: bool) -> GeneCatalog {
        let mut shapes: Vec<usize> = (0..20).collect();
        if is_newer {
            shapes.swap(2, 17);
        }
        let (neg, pos) = if is_newer { (7, 3) } else { (0, 1) };
        let templates = format!("shape_neg={{ index={neg} }} shape_pos={{ index={pos} }}");
        let shapes = shapes
            .into_iter()
            .map(|shape| format!("gene_shape_{shape}={{ {templates} }} "));
        parse_genes(&shapes.collect::<String>())
    }

    fn parse_genes(shapes: &str) -> GeneCatalog {
        let files = [
            "color_genes={ hair_color={} skin_color={} eye_color={} }",
            &format!("morph_genes={{ {shapes} }}"),
            "accessory_genes={ eye_accessory={ none={ index=0 } } }",
        ];
        let files = files.map(|text| ("test.txt".to_owned(), text.to_owned()));
        let catalog = GeneCatalog::parse(&files, String::new(), &RUNNING);
        catalog.unwrap_or_else(|error| panic!("{error}"))
    }

    /// A text for the older version, in which every gene has the same strengths.
    fn text() -> String {
        let mut text = String::from("ruler_designer_example={\n\ttype=male\n\tgenes={\n");
        for gene in catalog(false).genes {
            let template = if gene.name == "eye_accessory" {
                "none"
            } else {
                "shape_pos"
            };
            text += &if gene.is_color {
                format!("\t\t{}={{ 10 20 30 40 }}\n", gene.name)
            } else {
                format!(
                    "\t\t{}={{ \"{template}\" 144 \"{template}\" 115 }}\n",
                    gene.name
                )
            };
        }
        text + "\t}\n}"
    }

    fn values(raw: &[u8], catalog: &GeneCatalog, name: &str) -> [u8; 4] {
        let position = catalog
            .genes
            .iter()
            .position(|gene| gene.name == name)
            .unwrap();
        raw.as_chunks().0[position]
    }

    #[test]
    fn names_decide_and_not_positions() {
        let (older, newer) = (catalog(false), catalog(true));
        let old = to_raw(&text(), &older, &[0; 96]).unwrap();
        let new = to_raw(&text(), &newer, &[0; 96]).unwrap();
        assert_eq!((old.len(), new.len()), (96, 96));
        assert_eq!(values(&old, &older, "hair_color"), [10, 20, 30, 40]);
        for index in 0..20 {
            let name = format!("gene_shape_{index}");
            assert_eq!(values(&old, &older, &name), [1, 144, 1, 115]);
            assert_eq!(values(&new, &newer, &name), [3, 144, 3, 115]);
        }
        let imported = to_persistent(&new, &newer).unwrap();
        assert_eq!(parse_persistent(&imported), parse_persistent(&text()));
        assert_eq!(to_raw(&imported, &newer, &[0; 96]).unwrap(), new);
    }

    #[test]
    fn resolves_only_clear_templates() {
        let newer = catalog(true);
        let complete = to_raw(&text(), &newer, &[0; 96]).unwrap();
        // There is only one accessory, so an empty name can mean nothing else.
        let nameless = text().replace("\"none\"", "\"\"");
        assert_eq!(to_raw(&nameless, &newer, &[0; 96]).unwrap(), complete);

        let retired = text().replace("gene_shape_0={ \"shape_pos\"", "gene_shape_0={ \"retired\"");
        let mut current = complete.clone();
        current[3 * 4] = 7;
        let raw = to_raw(&retired, &newer, &current).unwrap();
        assert_eq!(values(&raw, &newer, "gene_shape_0"), [7, 144, 3, 115]);
        current[3 * 4] = 99;
        let refused = to_raw(&retired, &newer, &current).unwrap_err();
        assert!(
            refused.contains("gene_shape_0 has no template named “retired” in this installation")
        );

        // A template that is named like its gene is the standard one.
        let standard = "gene_shape_0={ shape_0={ index=2 } shape_pos={ index=5 } a={ index=6 } }";
        let standard = parse_genes(standard);
        let raw = to_raw(&retired, &standard, &[0; 20]).unwrap();
        assert_eq!(values(&raw, &standard, "gene_shape_0"), [2, 144, 5, 115]);
    }

    #[test]
    fn is_tolerant_about_other_genes() {
        let older = catalog(false);
        let complete = to_raw(&text(), &older, &[0; 96]).unwrap();
        let more = "\tgenes={\n\t\thairstyles={ \"all\" 0 \"all\" 0 }\n\t\tretired={ 1 2 3 4 }\n";
        let with_more = text().replace("\tgenes={\n", more);
        assert_eq!(to_raw(&with_more, &older, &[0; 96]).unwrap(), complete);

        let line = "\t\tgene_shape_19={ \"shape_pos\" 144 \"shape_pos\" 115 }\n";
        let mut current = complete.clone();
        current[22 * 4..23 * 4].copy_from_slice(&[0, 217, 1, 218]);
        for without in [
            text().replace(line, ""),
            text().replace(line, &format!("#{line}")),
        ] {
            assert_ne!(without, text());
            assert_eq!(to_raw(&without, &older, &current).unwrap(), current);
        }
        let refused = to_raw(&text(), &older, &current[4..]).unwrap_err();
        assert!(refused.contains("current DNA has the wrong length. No DNA was changed"));
        let swapped = text().replace(
            "skin_color={ 10 20 30 40 }",
            "skin_color={ \"a\" 1 \"a\" 1 }",
        );
        let refused = to_raw(&swapped, &older, &current).unwrap_err();
        assert!(refused.contains("skin_color has the wrong gene representation"));
    }

    #[test]
    fn comments_and_quotes_do_not_confuse_the_text() {
        let line = "\t\tgene_shape_0={";
        let duplicate = format!("\t\t# gene_shape_0={{ \"shape_neg\" 1 \"shape_neg\" 1 }}\n{line}");
        assert_eq!(
            parse_persistent(&text().replace(line, &duplicate)),
            parse_persistent(&text())
        );
        let quoted = text().replace(
            "gene_shape_0={ \"shape_pos\"",
            "gene_shape_0={ \"shape#pos\"",
        );
        assert!(parse_persistent(&quoted).is_ok());
        let quoted = quoted.replace("shape#pos", "shape}pos");
        let refused = parse_persistent(&quoted).unwrap_err();
        assert!(
            refused.contains("gene_shape_0 must have exactly four gene values"),
            "{refused}"
        );
        let tight = text()
            .replace("\t\t", "")
            .replace('=', " = ")
            .replace("\" 144 \"", "\"144.0\"");
        assert_eq!(parse_persistent(&tight), parse_persistent(&text()));
    }

    #[test]
    fn refuses_text_that_is_no_dna() {
        let with_gene = |gene: &str| text().replace("skin_color={ 10 20 30 40 }", gene);
        let deep = format!("genes={{{}", "{".repeat(64));
        for (text, expected) in [
            (" ".to_owned(), "empty or too large"),
            ("a".repeat(MAX_TEXT + 1), "empty or too large"),
            (text().replace("genes={", "genes"), "genes block is missing"),
            (
                text().replace("genes={", "morph_genes={"),
                "genes block is missing",
            ),
            (text().replace('}', ""), "genes block is not closed"),
            (
                text().replace("genes={", &deep),
                "genes block is nested too deeply",
            ),
            (text().replace("\t\t", "\t\t#"), "fewer than 20 valid genes"),
            (with_gene("= 1"), "invalid property"),
            (with_gene("skin_color 1"), "skin_color has no gene value"),
            (with_gene("skin_color=1"), "skin_color is not a gene block"),
            (
                with_gene("skin_color={ 1 2 3 }"),
                "skin_color must have exactly four gene values",
            ),
            (
                with_gene("skin_color={ 1 2 { 3 4 } }"),
                "must have exactly four gene values",
            ),
            (
                with_gene("skin_color={ 1 2 3 256 }"),
                "skin_color contains an invalid value",
            ),
            (
                with_gene("skin_color={ 1 2 3 -1 }"),
                "skin_color contains an invalid value",
            ),
            (
                with_gene("skin_color={ 1 2 3 0.5 }"),
                "skin_color contains an invalid value",
            ),
            (
                with_gene("skin_color={ 1 2 3 four }"),
                "skin_color contains an invalid value",
            ),
            (
                with_gene("skin_color={ 1 2 \"a\" 3 }"),
                "neither a color nor a template gene",
            ),
            (
                with_gene("Eye_Color={ 1 2 3 4 }"),
                "eye_color occurs more than once",
            ),
        ] {
            let refused = parse_persistent(&text).unwrap_err();
            assert!(refused.contains(expected), "{expected}: {refused}");
            assert!(!is_applicable_record(&text));
        }
    }

    #[test]
    fn reads_base64_with_complete_genes() {
        let older = catalog(false);
        let raw = to_raw(&text(), &older, &[0; 96]).unwrap();
        let base64 = encode_base64(&raw);
        assert_eq!(decode_base64(&format!("\n{base64}\n")).unwrap(), raw);
        assert_eq!(to_raw(&base64, &older, &[]).unwrap(), raw);
        for size in [80, 84, 88] {
            let text = encode_base64(&raw[..size]);
            assert_eq!(decode_base64(&text).unwrap(), raw[..size]);
            assert_eq!(
                decode_base64(text.trim_end_matches('=')).unwrap(),
                raw[..size]
            );
        }
        for (text, expected) in [
            (format!("{base64}A"), "invalid or incomplete"),
            (format!("{}!", &base64[1..]), "invalid or incomplete"),
            (format!("{base64}===="), "invalid or incomplete"),
            (base64[..76].to_owned(), "invalid or incomplete"),
            (base64[..124].to_owned(), "complete four-byte gene entries"),
            ("A".repeat(4 * 4 * 1000), "complete four-byte gene entries"),
            ("A".repeat(MAX_TEXT + 1), "empty or too large"),
        ] {
            let refused = decode_base64(&text).unwrap_err();
            assert!(refused.contains(expected), "{expected}: {refused}");
        }
        let refused = to_raw(&encode_base64(&raw[4..]), &older, &raw).unwrap_err();
        assert!(refused.contains("contains 23 genes, but this installation requires 24"));
        let mut unknown = raw.clone();
        unknown[3 * 4 + 2] = 254;
        let refused = to_raw(&encode_base64(&unknown), &older, &raw).unwrap_err();
        assert!(refused.contains("gene_shape_0 uses a template index that this installation"));
    }

    #[test]
    fn imports_only_bytes_that_fit_the_installation() {
        let older = catalog(false);
        let mut raw = to_raw(&text(), &older, &[0; 96]).unwrap();
        assert!(
            to_persistent(&raw[4..], &older)
                .unwrap_err()
                .contains("exactly 96 bytes")
        );
        raw[3 * 4] = 254;
        let refused = to_persistent(&raw, &older).unwrap_err();
        assert!(refused.contains("gene_shape_0 uses an unknown template index"));
    }

    #[test]
    fn only_dna_with_names_can_be_applied_from_the_archive() {
        assert!(is_applicable_record(&text()));
        assert!(!is_applicable_record(&encode_base64(&[0; 96])));
    }
}
