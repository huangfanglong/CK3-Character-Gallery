'use strict';

// CK3's four-byte gene array is positional. Keep persistent text as the archival
// representation, and construct bytes only against a catalog read from this installation.
const MAX_DNA_LENGTH = 1_000_000;
const MAX_GENES = 1000;
const UNSUPPORTED_GENES = /^(?:beards|hairstyles|clothes|headgear|secondary_headgears|additive_headgear|clothes_hoods|legwear|special_legwear|cloaks|props_left|props_right|animated_props|pose)$/;

function dnaError(message) { return new Error(`Live DNA: ${message}`); }
function geneName(value) { return /^[a-z][a-z0-9_]{0,119}$/.test(value) ? value : ''; }

function scriptTokens(text) {
  if (typeof text !== 'string' || text.length > 8_000_000) throw dnaError('a gene file is empty or too large.');
  const source = text.replace(/^\uFEFF/, '');
  const tokens = [];
  let index = 0;
  while (index < source.length) {
    const character = source[index];
    if (character === '#') {
      while (index < source.length && source[index] !== '\n' && source[index] !== '\r') index++;
      continue;
    }
    if (/\s/.test(character)) { index++; continue; }
    if (['{', '}', '='].includes(character)) { tokens.push(character); index++; continue; }
    if (character === '"') {
      const start = ++index;
      while (index < source.length && !['"', '\r', '\n'].includes(source[index])) index++;
      if (source[index] !== '"') throw dnaError('a gene file has an unclosed quoted value.');
      tokens.push(`"${source.slice(start, index)}"`);
      index++;
      continue;
    }
    const start = index;
    while (index < source.length && !/\s/.test(source[index]) && !['{', '}', '=', '"', '#'].includes(source[index])) index++;
    tokens.push(source.slice(start, index));
  }
  return tokens;
}

function scriptBlock(tokens, start = 0, nested = false, depth = 0) {
  if (depth > 64) throw dnaError('a gene file is nested too deeply (maximum 64 levels).');
  const result = [];
  let index = start;
  while (index < tokens.length) {
    const key = tokens[index];
    if (key === '}') {
      if (!nested) throw dnaError('a gene file has an unexpected closing brace.');
      return { children: result, next: index + 1 };
    }
    if (key === '=') throw dnaError('a gene file has invalid syntax.');
    if (key === '{') {
      if (!nested) throw dnaError('a gene file has an unexpected opening brace.');
      const child = scriptBlock(tokens, index + 1, true, depth + 1);
      result.push({ children: child.children });
      index = child.next;
      continue;
    }
    /* Clausewitz gene files contain positional lists and anonymous blocks as well as
       key/value properties (for example blend_range={ 0.0 0.0 } and age curves).
       Preserve those values as syntax nodes; only indexed gene templates are consumed
       by the DNA codec below. Persistent DNA itself retains its separate strict parser. */
    if (tokens[index + 1] !== '=') {
      if (!nested) throw dnaError(`a gene file has an invalid property near “${key}”.`);
      result.push({ value: key.replace(/^"|"$/g, '') });
      index += 1;
      continue;
    }
    if (tokens[index + 2] === '{') {
      const child = scriptBlock(tokens, index + 3, true, depth + 1);
      result.push({ key, children: child.children });
      index = child.next;
    } else {
      const value = tokens[index + 2];
      if (value === undefined || ['}', '=', '{'].includes(value)) throw dnaError(`the gene property “${key}” has no value.`);
      result.push({ key, value: value.replace(/^"|"$/g, '') });
      index += 3;
    }
  }
  if (nested) throw dnaError('a gene file has an unclosed block.');
  return { children: result, next: index };
}

function parseGeneScript(text) { return scriptBlock(scriptTokens(text)).children; }
function childrenOf(node, key) { return node?.children?.filter((child) => child.key === key) || []; }
function directIndex(node) {
  const indexes = node.children.filter((child) => child.key === 'index' && child.value !== undefined);
  if (indexes.length !== 1 || !/^\d{1,3}$/.test(indexes[0].value) || Number(indexes[0].value) > 255) return null;
  return Number(indexes[0].value);
}

const GENE_GROUPS = { color_genes: 'color', morph_genes: 'morph', accessory_genes: 'accessory' };

function createGeneCatalog(sources) {
  if (!Array.isArray(sources) || !sources.length) throw dnaError('no installation gene files were supplied.');
  const genes = [];
  const byName = new Map();
  const specialByName = new Set();
  for (const source of sources) {
    const root = { children: parseGeneScript(source.text) };
    const expected = { color: 'color_genes', morph: 'morph_genes', accessory: 'accessory_genes' }[source.kind];
    const groups = expected ? childrenOf(root, expected) : root.children.filter((child) => GENE_GROUPS[child.key]);
    if (expected && groups.length !== 1) throw dnaError(`${expected} must occur exactly once in ${source.name || 'the gene file'}.`);
    for (const group of groups) {
      const kind = GENE_GROUPS[group.key];
      if (!group.children) throw dnaError(`${group.key} is not a gene block in ${source.name || 'the gene file'}.`);
      for (const node of group.children) {
        const name = geneName(node.key);
        if (!name || !node.children) throw dnaError(`an invalid gene occurs in ${source.name || 'the gene file'}.`);
        const templates = {};
        const byIndex = new Map();
        for (const template of node.children) {
          if (!template.children) continue;
          const index = directIndex(template);
          if (index === null) continue;
          if (!geneName(template.key) || byIndex.has(index)) throw dnaError(`${name} has ambiguous template indices.`);
          if (Object.hasOwn(templates, template.key)) throw dnaError(`${name} has a duplicate template name.`);
          templates[template.key] = index;
          byIndex.set(index, template.key);
        }
        if (kind !== 'color' && byIndex.size === 0) throw dnaError(`${name} has no indexed templates.`);
        const gene = { name, color: kind === 'color', templates, byIndex };
        const previous = byName.get(name);
        if (previous) {
          if (previous.color !== gene.color) throw dnaError(`${name} changes its gene representation between overrides.`);
          /* CK3 replaces an overridden definition in place. Moving it to the end would
             misalign every following four-byte value in the live positional array. */
          genes[genes.indexOf(previous)] = gene;
        } else genes.push(gene);
        byName.set(name, gene);
      }
    }
    /* special_genes are persistent-text appearance entries, not raw character DNA.
       Record their names so Apply can explicitly exclude them instead of misclassifying
       modded hair, clothes, or visual traits as unknown raw genes. */
    for (const special of childrenOf(root, 'special_genes')) {
      for (const group of special.children || []) {
        if (!GENE_GROUPS[group.key]) continue;
        for (const node of group.children || []) {
          const name = geneName(node.key);
          if (name) specialByName.add(name);
        }
      }
    }
  }
  if (!genes.length || genes.length > MAX_GENES) throw dnaError('the installation gene count is unsupported.');
  return { genes, byName, specialByName, hash: '' };
}

function stripPersistentComments(text) {
  let output = '';
  let quote = false;
  for (let index = 0; index < text.length; index++) {
    const character = text[index];
    if (character === '"') quote = !quote;
    if (character === '#' && !quote) {
      while (index < text.length && text[index] !== '\n' && text[index] !== '\r') index++;
      if (index >= text.length) break;
      output += text[index];
      continue;
    }
    output += character;
  }
  return output;
}

function genesBody(text) {
  if (typeof text !== 'string' || !text.trim() || text.length > MAX_DNA_LENGTH) throw dnaError('the persistent DNA is empty or too large.');
  const source = stripPersistentComments(text);
  const open = /\bgenes\s*=\s*\{/.exec(source);
  if (!open) throw dnaError('the genes block is missing.');
  let depth = 1;
  let quote = false;
  for (let i = open.index + open[0].length; i < source.length; i++) {
    if (source[i] === '"') { quote = !quote; continue; }
    if (quote) continue;
    if (source[i] === '{') {
      depth++;
      if (depth > 64) throw dnaError('the genes block is nested too deeply (maximum 64 levels).');
    } else if (source[i] === '}') {
      depth--;
      if (depth === 0) return source.slice(open.index + open[0].length, i);
    }
  }
  throw dnaError('the genes block is not closed.');
}

function parsePersistentDna(text) {
  const body = genesBody(text);
  const entries = new Map();
  let index = 0;
  while (index < body.length) {
    const whitespace = /^\s+/.exec(body.slice(index));
    if (whitespace) { index += whitespace[0].length; continue; }
    const key = /^[a-z][a-z0-9_]{0,119}/i.exec(body.slice(index));
    if (!key) throw dnaError('the genes block contains an invalid property.');
    const name = key[0].toLowerCase();
    index += key[0].length;
    const beforeEquals = /^\s*/.exec(body.slice(index))[0].length;
    index += beforeEquals;
    if (body[index] !== '=') throw dnaError(`${name} has no gene value.`);
    index += 1;
    index += /^\s*/.exec(body.slice(index))[0].length;
    if (body[index] !== '{') throw dnaError(`${name} is not a gene block.`);
    const open = index++;
    let depth = 1;
    let quote = false;
    while (index < body.length && depth) {
      if (body[index] === '"') quote = !quote;
      else if (!quote && body[index] === '{') depth++;
      else if (!quote && body[index] === '}') depth--;
      index++;
    }
    if (depth) throw dnaError(`${name} has an unclosed gene block.`);
    const value = body.slice(open + 1, index - 1);
    if (/[{}]/.test(value)) throw dnaError(`${name} must have exactly four gene values.`);
    if (entries.has(name)) throw dnaError(`${name} occurs more than once.`);
    const tokens = [...value.matchAll(/"([^"\r\n]{0,120})"|(-?\d+(?:\.\d+)?)|([^\s]+)/g)];
    if (tokens.length !== 4) throw dnaError(`${name} must have exactly four gene values.`);
    const parts = tokens.map((part) => part[1] !== undefined ? { template: part[1] } : part[2] !== undefined ? { value: Number(part[2]) } : { invalid: part[3] });
    if (parts.some((part) => part.invalid !== undefined || (part.value !== undefined && (!Number.isInteger(part.value) || part.value < 0 || part.value > 255)))) {
      throw dnaError(`${name} contains an invalid value.`);
    }
    const color = parts.every((part) => part.value !== undefined);
    const morph = parts.every((part, partIndex) => partIndex % 2 === 0 ? part.template !== undefined : part.value !== undefined);
    if (!color && !morph) throw dnaError(`${name} is neither a color nor a template gene.`);
    if (entries.size >= MAX_GENES) throw dnaError('the DNA contains too many genes.');
    entries.set(name, { name, color, parts });
  }
  if (entries.size < 20) throw dnaError('the persistent DNA has fewer than 20 valid genes.');
  const source = stripPersistentComments(text);
  const type = /\btype\s*=\s*"?(male|female|boy|girl)\b/i.exec(source.slice(0, /\bgenes\s*=\s*\{/.exec(source).index))?.[1].toLowerCase() || '';
  return { entries, type };
}

function byte(value, label) {
  if (!Number.isInteger(value) || value < 0 || value > 255) throw dnaError(`${label} is outside the byte range.`);
  return value;
}

function persistentDnaToRaw(text, catalog, options = {}) {
  const { entries } = parsePersistentDna(text);
  const baseRaw = options.baseRaw;
  if (baseRaw !== undefined && (!Buffer.isBuffer(baseRaw) || baseRaw.length !== catalog.genes.length * 4)) {
    throw dnaError('the selected character’s current DNA has the wrong length. No DNA was changed.');
  }
  const unsupported = [];
  const ignored = [];
  for (const name of entries.keys()) {
    if (!catalog.byName.has(name)) (UNSUPPORTED_GENES.test(name) || catalog.specialByName?.has(name) ? unsupported : ignored).push(name);
  }
  const missing = catalog.genes.filter((gene) => !entries.has(gene.name)).map((gene) => gene.name);
  /* CK3's portrait editor reads persistent DNA by gene name rather than requiring the
     exact active catalog. Keep this path equally tolerant, but make missing genes an
     explicit patch over the previewed target instead of inventing default values. */
  if (missing.length && !baseRaw) throw dnaError(`the persistent DNA is missing ${missing.slice(0, 8).join(', ')}${missing.length > 8 ? '…' : ''}; the selected character’s current DNA is required to preserve those genes. No DNA was changed.`);
  const preserved = [];
  const remappedTemplates = [];
  const retainedTemplates = [];
  const bytes = [];
  for (const [index, gene] of catalog.genes.entries()) {
    const entry = entries.get(gene.name);
    if (!entry) {
      preserved.push(gene.name);
      bytes.push(...baseRaw.subarray(index * 4, index * 4 + 4));
      continue;
    }
    if (entry.color !== gene.color) throw dnaError(`${gene.name} has the wrong gene representation.`);
    if (gene.color) bytes.push(...entry.parts.map((part) => part.value));
    else {
      for (let strand = 0; strand < 2; strand++) {
        const name = entry.parts[strand * 2].template;
        let templateIndex;
        if (Object.hasOwn(gene.templates, name)) templateIndex = gene.templates[name];
        else {
          /* Older saves and AGOT releases can contain empty or retired template names.
             Resolve only choices that are unambiguous in the active files. For a genuinely
             ambiguous shape, retain the target's current template instead of guessing a
             different face or dragon; the archived scalar value still applies. */
          const canonicalName = gene.name.replace(/^gene_/, '');
          if (gene.byIndex.size === 1) {
            templateIndex = gene.byIndex.keys().next().value;
            remappedTemplates.push(gene.name);
          } else if (Object.hasOwn(gene.templates, canonicalName)) {
            templateIndex = gene.templates[canonicalName];
            remappedTemplates.push(gene.name);
          } else if (baseRaw && gene.byIndex.has(baseRaw[index * 4 + strand * 2])) {
            templateIndex = baseRaw[index * 4 + strand * 2];
            retainedTemplates.push(gene.name);
          } else throw dnaError(`${gene.name} has no template named “${name}” in this installation. No DNA was changed.`);
        }
        bytes.push(byte(templateIndex, `${gene.name} template`), entry.parts[strand * 2 + 1].value);
      }
    }
  }
  const raw = Buffer.from(bytes);
  return { raw, report: conversionReport(catalog, unsupported, { ignored, preserved, remappedTemplates, retainedTemplates }) };
}

function conversionReport(catalog, unsupported, { ignored = [], preserved = [], remappedTemplates = [], retainedTemplates = [] } = {}) {
  const excluded = [...new Set(unsupported)];
  const details = ['Hair, beard, clothing, and other special appearance entries are not part of CK3’s raw DNA array'];
  if (excluded.length) details.push(`${excluded.length} special appearance entr${excluded.length === 1 ? 'y was' : 'ies were'} excluded`);
  if (ignored.length) details.push(`${ignored.length} unknown gene${ignored.length === 1 ? ' was' : 's were'} ignored`);
  if (preserved.length) details.push(`${preserved.length} missing gene${preserved.length === 1 ? ' retains' : 's retain'} the selected character’s current values`);
  if (remappedTemplates.length) details.push(`${remappedTemplates.length} obsolete template reference${remappedTemplates.length === 1 ? ' was' : 's were'} remapped through active gene metadata`);
  if (retainedTemplates.length) details.push(`${retainedTemplates.length} unresolved template reference${retainedTemplates.length === 1 ? ' uses' : 's use'} the selected character’s current template${retainedTemplates.length === 1 ? '' : 's'}`);
  return {
    geneCount: catalog.genes.length,
    catalogHash: catalog.hash || '',
    excluded,
    message: `${catalog.genes.length - preserved.length} supplied genes mapped to this installation. ${details.join('; ')}.`,
  };
}

function decodeBase64Dna(text) {
  if (typeof text !== 'string' || text.length > MAX_DNA_LENGTH) throw dnaError('the Base64 DNA is empty or too large.');
  const compact = text.trim().replace(/\s+/g, '');
  if (compact.length < 80 || compact.length % 4 === 1 || !/^[A-Za-z0-9+/]+={0,2}$/.test(compact)) throw dnaError('the Base64 DNA is invalid or incomplete.');
  let raw;
  try { raw = Buffer.from(compact.padEnd(Math.ceil(compact.length / 4) * 4, '='), 'base64'); }
  catch { throw dnaError('the Base64 DNA could not be decoded.'); }
  if (raw.length < 80 || raw.length > MAX_GENES * 4 || raw.length % 4 !== 0) throw dnaError('the Base64 DNA must contain complete four-byte gene entries.');
  return raw;
}

function base64DnaToRaw(text, catalog) {
  const raw = decodeBase64Dna(text);
  if (raw.length !== catalog.genes.length * 4) throw dnaError(`the Base64 DNA contains ${raw.length / 4} genes, but this installation requires ${catalog.genes.length}. No DNA was changed.`);
  for (const [index, gene] of catalog.genes.entries()) {
    if (gene.color) continue;
    if (!gene.byIndex.has(raw[index * 4]) || !gene.byIndex.has(raw[index * 4 + 2])) throw dnaError(`${gene.name} uses a template index that this installation does not define. No DNA was changed.`);
  }
  const report = conversionReport(catalog, []);
  report.message = `${catalog.genes.length} positional genes read from Base64 DNA. Base64 does not identify gene names or templates, so confirm that it matches this game version and enabled mods. Hair, beard, clothing, and other special appearance entries are not included.`;
  return { raw, report };
}

function dnaToRaw(text, catalog, options = {}) {
  return /\bgenes\s*=\s*\{/.test(text) ? persistentDnaToRaw(text, catalog, options) : base64DnaToRaw(text, catalog);
}

function rawToPersistentDna(raw, catalog, options = {}) {
  if (!Buffer.isBuffer(raw) || raw.length !== catalog.genes.length * 4 || raw.length === 0) {
    throw dnaError(`the raw array must contain exactly ${catalog.genes.length * 4} bytes for this installation.`);
  }
  const lines = [];
  for (let index = 0; index < catalog.genes.length; index++) {
    const gene = catalog.genes[index];
    const values = [...raw.subarray(index * 4, index * 4 + 4)];
    if (gene.color) lines.push(`\t\t${gene.name}={ ${values.join(' ')} }`);
    else {
      const first = gene.byIndex.get(values[0]);
      const second = gene.byIndex.get(values[2]);
      if (!first || !second) throw dnaError(`${gene.name} uses an unknown template index. The live DNA was not imported.`);
      lines.push(`\t\t${gene.name}={ "${first}" ${values[1]} "${second}" ${values[3]} }`);
    }
  }
  const type = ['male', 'female', 'boy', 'girl'].includes(options.type) ? `\n\ttype=${options.type}` : '';
  return `ruler_designer_live={${type}\n\tgenes={\n${lines.join('\n')}\n\t}\n}`;
}

module.exports = { createGeneCatalog, parseGeneScript, parsePersistentDna, persistentDnaToRaw, decodeBase64Dna, base64DnaToRaw, dnaToRaw, rawToPersistentDna };
