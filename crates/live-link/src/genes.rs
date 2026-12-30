//! The genes that an installation defines, read from CK3's script files.

use crate::error::{self, dna_error};
use crate::process::Stop;

const MAX_FILE: usize = 8_000_000;
const MAX_DEPTH: usize = 64;
const MAX_NAME: usize = 120;
pub(crate) const MAX_GENES: usize = 1000;

pub(crate) struct Gene {
    pub name: String,
    /// Four numbers. Every other gene has two pairs of a template and its strength.
    pub is_color: bool,
    templates: Vec<(String, u8)>,
}

impl Gene {
    pub fn template_index(&self, name: &str) -> Option<u8> {
        self.templates
            .iter()
            .find(|template| template.0 == name)
            .map(|template| template.1)
    }

    pub fn template_name(&self, index: u8) -> Option<&str> {
        self.templates
            .iter()
            .find(|template| template.1 == index)
            .map(|template| &*template.0)
    }

    pub fn only_template(&self) -> Option<u8> {
        match &*self.templates {
            [template] => Some(template.1),
            _ => None,
        }
    }

    fn parse(node: &Node, is_color: bool, file: &str) -> Result<Self, String> {
        let invalid = || dna_error(format_args!("an invalid gene occurs in {file}."));
        let name = node.key.filter(|key| is_name(key)).ok_or_else(invalid)?;
        let mut templates: Vec<(String, u8)> = Vec::new();
        for property in node.children().ok_or_else(invalid)? {
            let Some(index) = property.children().and_then(template_index) else {
                continue;
            };
            let template = property.key.filter(|key| is_name(key));
            let Some(template) =
                template.filter(|_| templates.iter().all(|other| other.1 != index))
            else {
                return Err(dna_error(format_args!(
                    "{name} has ambiguous template indices."
                )));
            };
            if templates.iter().any(|other| other.0 == template) {
                return Err(dna_error(format_args!(
                    "{name} has a duplicate template name."
                )));
            }
            templates.push((template.to_owned(), index));
        }
        if !is_color && templates.is_empty() {
            return Err(dna_error(format_args!("{name} has no indexed templates.")));
        }
        Ok(Self {
            name: name.to_owned(),
            is_color,
            templates,
        })
    }
}

/// The genes of an installation, in the order in which the game keeps their values.
pub(crate) struct GeneCatalog {
    pub genes: Vec<Gene>,
    /// Identifies the files that the genes were read from.
    pub hash: String,
}

impl GeneCatalog {
    /// Expects the name and text of each file, in the order in which CK3 reads them.
    pub fn parse(files: &[(String, String)], hash: String, stop: &Stop) -> error::Result<Self> {
        let too_many = || dna_error("the installation gene count is unsupported.");
        let mut genes: Vec<Gene> = Vec::new();
        for (file, text) in files {
            stop.check()?;
            for group in parse_script(text)? {
                let (key, is_color) = match group.key {
                    Some(key @ "color_genes") => (key, true),
                    Some(key @ ("morph_genes" | "accessory_genes")) => (key, false),
                    /* Special genes are among the rest. Hair, clothes and the like are part of the
                    text, but not of the values that the game keeps for a character. */
                    _ => continue,
                };
                let Some(nodes) = group.children() else {
                    let problem = format_args!("{key} is not a gene block in {file}.");
                    return Err(dna_error(problem).into());
                };
                for node in nodes {
                    let gene = Gene::parse(node, is_color, file)?;
                    match genes.iter().position(|other| other.name == gene.name) {
                        Some(at) if genes[at].is_color != is_color => {
                            let problem = "changes its gene representation between overrides.";
                            return Err(dna_error(format_args!("{} {problem}", gene.name)).into());
                        }
                        /* CK3 replaces an overridden definition in place. Moving it to the end
                        would misalign every following value of the live array. */
                        Some(at) => genes[at] = gene,
                        None if genes.len() == MAX_GENES => return Err(too_many().into()),
                        None => genes.push(gene),
                    }
                }
            }
        }
        if genes.is_empty() {
            Err(too_many().into())
        } else {
            Ok(Self { genes, hash })
        }
    }
}

fn is_name(text: &str) -> bool {
    let is_part = |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_');
    text.len() <= MAX_NAME
        && text.starts_with(|letter: char| letter.is_ascii_lowercase())
        && text.bytes().all(is_part)
}

fn template_index(nodes: &[Node]) -> Option<u8> {
    let mut indexes = nodes
        .iter()
        .filter(|node| node.key == Some("index"))
        .filter_map(Node::value);
    let index = indexes.next().filter(|index| index.len() <= 3)?;
    if indexes.next().is_some() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    index.parse().ok()
}

/// A property, or a value or block without a name. Script files use those for lists and curves.
pub(crate) struct Node<'a> {
    pub key: Option<&'a str>,
    content: Content<'a>,
}

enum Content<'a> {
    Value(&'a str),
    Block(Vec<Node<'a>>),
}

impl<'a> Node<'a> {
    pub fn value(&self) -> Option<&'a str> {
        match self.content {
            Content::Value(value) => Some(value),
            Content::Block(_) => None,
        }
    }

    fn children(&self) -> Option<&[Self]> {
        match &self.content {
            Content::Value(_) => None,
            Content::Block(nodes) => Some(nodes),
        }
    }
}

pub(crate) fn parse_script(text: &str) -> Result<Vec<Node<'_>>, String> {
    parse_block(&mut &*split_tokens(text)?, 0)
}

#[derive(Clone, Copy)]
enum Token<'a> {
    Open,
    Close,
    Equals,
    /// Quoted texts keep their quotes until it is clear that they are values.
    Text(&'a str),
}

fn split_tokens(text: &str) -> Result<Vec<Token<'_>>, String> {
    if text.len() > MAX_FILE {
        return Err(dna_error("a gene file is empty or too large."));
    }
    // Files that were joined can have a byte order mark anywhere.
    let is_space = |letter: char| letter.is_whitespace() || letter == '\u{feff}';
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let length = match first {
            '#' => rest.find(['\n', '\r']).unwrap_or(rest.len()),
            '{' | '}' | '=' => {
                tokens.push(match first {
                    '{' => Token::Open,
                    '}' => Token::Close,
                    _ => Token::Equals,
                });
                1
            }
            '"' => {
                let end = rest[1..].find(['"', '\n', '\r']).map(|end| end + 1);
                let length = end
                    .filter(|end| rest[*end..].starts_with('"'))
                    .map(|end| end + 1);
                let length =
                    length.ok_or_else(|| dna_error("a gene file has an unclosed quoted value."))?;
                tokens.push(Token::Text(&rest[..length]));
                length
            }
            _ if is_space(first) => first.len_utf8(),
            _ => {
                let ends =
                    |letter| is_space(letter) || matches!(letter, '{' | '}' | '=' | '"' | '#');
                let length = rest.find(ends).unwrap_or(rest.len());
                tokens.push(Token::Text(&rest[..length]));
                length
            }
        };
        rest = &rest[length..];
    }
    Ok(tokens)
}

/// Parses up to the closing brace, and the outermost level up to the end.
fn parse_block<'a>(tokens: &mut &[Token<'a>], depth: usize) -> Result<Vec<Node<'a>>, String> {
    if depth > MAX_DEPTH {
        return Err(dna_error(
            "a gene file is nested too deeply (maximum 64 levels).",
        ));
    }
    let nested = depth > 0;
    let mut nodes = Vec::new();
    loop {
        let (key, content) = match **tokens {
            [] if nested => return Err(dna_error("a gene file has an unclosed block.")),
            [] => return Ok(nodes),
            [Token::Close, ref rest @ ..] if nested => {
                *tokens = rest;
                return Ok(nodes);
            }
            [Token::Close, ..] => {
                return Err(dna_error("a gene file has an unexpected closing brace."));
            }
            [Token::Equals, ..] => return Err(dna_error("a gene file has invalid syntax.")),
            [Token::Open, ref rest @ ..] if nested => {
                *tokens = rest;
                (None, Content::Block(parse_block(tokens, depth + 1)?))
            }
            [Token::Open, ..] => {
                return Err(dna_error("a gene file has an unexpected opening brace."));
            }
            [Token::Text(key), Token::Equals, Token::Open, ref rest @ ..] => {
                *tokens = rest;
                (Some(key), Content::Block(parse_block(tokens, depth + 1)?))
            }
            [
                Token::Text(key),
                Token::Equals,
                Token::Text(value),
                ref rest @ ..,
            ] => {
                *tokens = rest;
                (Some(key), Content::Value(unquoted(value)))
            }
            [Token::Text(key), Token::Equals, ..] => {
                return Err(dna_error(format_args!(
                    "the gene property “{key}” has no value."
                )));
            }
            [Token::Text(value), ref rest @ ..] if nested => {
                *tokens = rest;
                (None, Content::Value(unquoted(value)))
            }
            [Token::Text(key), ..] => {
                let problem = format_args!("a gene file has an invalid property near “{key}”.");
                return Err(dna_error(problem));
            }
        };
        nodes.push(Node { key, content });
    }
}

fn unquoted(text: &str) -> &str {
    text.strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::RUNNING;

    fn parse(text: &str) -> Result<GeneCatalog, String> {
        let files = [("test.txt".to_owned(), text.to_owned())];
        GeneCatalog::parse(&files, String::new(), &RUNNING).map_err(|error| error.to_string())
    }

    fn problem(text: &str) -> String {
        parse(text).err().expect("the file is refused")
    }

    #[test]
    fn reads_lists_and_nameless_blocks() {
        let catalog = parse(
            "color_genes={ skin_color={ range={ 0.0 1.0 } defaults={ { min=0.0 max=1.0 } } } }
             morph_genes={ gene_a={ neg={ index=0 } pos={ index=1 values={ 0.0 { 1 2 } } } } }",
        )
        .unwrap();
        let names: Vec<_> = catalog
            .genes
            .iter()
            .map(|gene| (&*gene.name, gene.is_color))
            .collect();
        assert_eq!(names, [("skin_color", true), ("gene_a", false)]);
        assert_eq!(catalog.genes[1].template_index("pos"), Some(1));
        assert_eq!(catalog.genes[1].template_name(0), Some("neg"));
    }

    #[test]
    fn a_hash_in_quotes_is_no_comment() {
        let catalog = parse(
            "\u{feff}morph_genes={gene_a={pos={index=1 note=\"value # no comment\"}}} # a comment\n",
        )
        .unwrap();
        assert_eq!(catalog.genes[0].only_template(), Some(1));
    }

    #[test]
    fn special_genes_have_no_place_in_the_array() {
        let catalog = parse(
            "morph_genes={ gene_a={ pos={ index=1 } } }
             special_genes={ accessory_genes={ silver_hair={ hair={ index=0 } } } }",
        )
        .unwrap();
        assert_eq!(catalog.genes.len(), 1);
    }

    #[test]
    fn refuses_definitions_that_are_not_clear() {
        for (text, expected) in [
            ("", "gene count is unsupported"),
            (
                "morph_genes={ gene_a={ neg={ index=0 } pos={ index=0 } } }",
                "ambiguous template",
            ),
            (
                "morph_genes={ gene_a={ neg={ index=0 } neg={ index=1 } } }",
                "duplicate template",
            ),
            (
                "morph_genes={ gene_a={ neg={ index=256 } } }",
                "no indexed templates",
            ),
            (
                "morph_genes={ Gene_a={ neg={ index=0 } } }",
                "invalid gene occurs in test.txt",
            ),
            (
                "color_genes={ a={} } morph_genes={ a={ b={ index=0 } } }",
                "gene representation",
            ),
            ("color_genes=none", "color_genes is not a gene block"),
            ("color_genes={ a={ }", "unclosed block"),
            ("color_genes={ } }", "unexpected closing brace"),
            ("{ }", "unexpected opening brace"),
            ("color_genes = = 1", "“color_genes” has no value"),
            ("= 1", "invalid syntax"),
            ("color_genes { }", "invalid property near “color_genes”"),
            ("a=\"open\n\"", "unclosed quoted value"),
        ] {
            assert!(
                problem(text).contains(expected),
                "{text}: {}",
                problem(text)
            );
        }
    }

    #[test]
    fn limits_depth_and_size() {
        let deep = "a={".repeat(5000) + &"}".repeat(5000);
        assert!(problem(&deep).contains("nested too deeply"));
        assert!(problem(&" ".repeat(MAX_FILE + 1)).contains("too large"));
        let genes: String = (0..=MAX_GENES)
            .map(|index| format!("gene_{index}={{}} "))
            .collect();
        assert!(problem(&format!("color_genes={{ {genes} }}")).contains("count is unsupported"));
    }
}
