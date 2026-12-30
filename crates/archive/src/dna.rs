//! The DNA text that CK3 copies to the clipboard.

use std::iter;

use crate::rules::{is_space, text_length, trim};

const MAX_LENGTH: usize = 1_000_000;

/// Whether a text looks like the DNA of a CK3 character, as a script or in Base64.
pub fn is_valid_dna(text: &str) -> bool {
    if text_length(text) > MAX_LENGTH {
        return false;
    }
    let text = trim(text);
    is_script(text) || is_base64(text)
}

/// `name={ genes={ hair_color={ 10 20 10 20 } } }`
fn is_script(text: &str) -> bool {
    let after_name = text.trim_start_matches(|next| is_word(next) || next == '.' || next == '-');
    let mut blocks = words(text)
        .filter(|(_, after)| opens_block(after))
        .map(|(word, _)| word);
    after_name.len() < text.len()
        && opens_block(after_name)
        && blocks.clone().any(|name| name == "genes")
        && blocks.any(is_gene)
        && has_balanced_braces(text)
}

fn is_gene(name: &str) -> bool {
    let continues = |start| {
        name.strip_prefix(start)
            .is_some_and(|rest| !rest.is_empty())
    };
    matches!(name, "hair_color" | "skin_color" | "eye_color")
        || continues("gene_")
        || continues("face_detail_")
}

fn is_base64(text: &str) -> bool {
    let text: String = text.chars().filter(|next| !is_space(*next)).collect();
    let data = text.trim_end_matches('=');
    // The padding may be missing, but it must not be wrong.
    let missing_padding = (4 - text.len() % 4) % 4;
    let padding = text.len() - data.len() + missing_padding;
    padding < 3
        && data.len() * 3 / 4 >= 60
        && data
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// Every word of a text, together with everything behind it.
fn words(text: &str) -> impl Iterator<Item = (&str, &str)> + Clone {
    let mut rest = text;
    iter::from_fn(move || {
        rest = rest.trim_start_matches(|next| !is_word(next));
        let end = rest.find(|next| !is_word(next)).unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        rest = after;
        (!word.is_empty()).then_some((word, after))
    })
}

fn opens_block(text: &str) -> bool {
    skip_space(text)
        .strip_prefix('=')
        .is_some_and(|text| skip_space(text).starts_with('{'))
}

fn has_balanced_braces(text: &str) -> bool {
    let mut depth = 0;
    let mut quoted = false;
    let mut previous = ' ';
    for next in text.chars() {
        match next {
            '"' if previous != '\\' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted && depth == 0 => return false,
            '}' if !quoted => depth -= 1,
            _ => {}
        }
        previous = next;
    }
    depth == 0
}

/// Copies the first allele of every gene over the second one, so that
/// `gene_age={ "old_1" 80 "old_2" 40 }` becomes `gene_age={ "old_1" 80 "old_1" 80 }`.
pub fn homogenize_dna(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut copied = 0;
    for (_, after) in words(text) {
        let gene = text.len() - after.len();
        if gene < copied {
            continue;
        }
        if let Some((alleles, value, count, rest)) = read_gene(after) {
            result.push_str(&text[copied..gene + alleles]);
            result.push_str(&format!("{value} {count} {value} {count} }}"));
            copied = text.len() - rest.len();
        }
    }
    result.push_str(&text[copied..]);
    result
}

/// Reads `={ value count value count }`. Returns the position of the first value, that value
/// with its count, and the text behind the gene.
fn read_gene(text: &str) -> Option<(usize, &str, &str, &str)> {
    let alleles = skip_space(skip_space(text).strip_prefix('=')?).strip_prefix('{')?;
    let alleles = skip_space(alleles);
    let (value, rest) = read_value(alleles)?;
    let (count, rest) = read_number(after_space(rest)?)?;
    let (_, rest) = read_value(after_space(rest)?)?;
    let (_, rest) = read_number(after_space(rest)?)?;
    let rest = skip_space(rest).strip_prefix('}')?;
    Some((text.len() - alleles.len(), value, count, rest))
}

/// A name in quotation marks, or a number.
fn read_value(text: &str) -> Option<(&str, &str)> {
    let Some(name) = text.strip_prefix('"') else {
        return read_number(text);
    };
    let length = name.find('"')?;
    (length > 0).then(|| text.split_at(length + 2))
}

fn read_number(text: &str) -> Option<(&str, &str)> {
    let length = text
        .find(|next: char| !next.is_ascii_digit())
        .unwrap_or(text.len());
    (length > 0).then(|| text.split_at(length))
}

fn skip_space(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// The text behind white space, or `None` if there is none.
fn after_space(text: &str) -> Option<&str> {
    let rest = skip_space(text);
    (rest.len() < text.len()).then_some(rest)
}
