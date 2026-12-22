const crypto = require('node:crypto');
const fs = require('node:fs/promises');
const path = require('node:path');
const { MAX_COLLECTION_NAME_LENGTH } = require('./collection-rules.cjs');

const defaultGalleries = () => [{ name: 'Default', characters: [] }];

async function writeArchiveFile(file, galleries) {
  const temporary = `${file}.tmp`;
  try {
    await fs.writeFile(temporary, JSON.stringify(galleries, null, 2));
    await fs.rename(temporary, file);
  } catch (error) {
    try { await fs.rm(temporary, { force: true }); }
    catch (cleanupError) { error.cleanupError = cleanupError; }
    throw error;
  }
}

/* One record that fails here would otherwise keep the whole gallery from loading. */
function validCharacter(character) {
  return Boolean(character)
    && typeof character === 'object' && !Array.isArray(character)
    && typeof character.id === 'string' && Boolean(character.id)
    && typeof character.name === 'string'
    && (character.dna === undefined || character.dna === null || typeof character.dna === 'string');
}

function validCollection(gallery) {
  return Boolean(gallery)
    && typeof gallery === 'object' && !Array.isArray(gallery)
    && typeof gallery.name === 'string' && Boolean(gallery.name.trim())
    && Array.isArray(gallery.characters);
}

function validArchive(galleries) {
  return Array.isArray(galleries)
    && galleries.every((gallery) => validCollection(gallery) && gallery.characters.every(validCharacter));
}

/* One malformed entry must not hide every other character. Keep the usable collections
   and records, and count what was left out so the caller can preserve the original. */
function usableArchive(parsed) {
  if (!Array.isArray(parsed)) return null;
  let damaged = 0;
  const keep = (entries, valid) => {
    const usable = entries.filter(valid);
    damaged += entries.length - usable.length;
    return usable;
  };
  const galleries = keep(parsed, validCollection).map((gallery) => {
    const characters = keep(gallery.characters, validCharacter);
    return characters.length === gallery.characters.length ? gallery : { ...gallery, characters };
  });
  return damaged && !galleries.length ? null : { galleries, damaged };
}

/* The app finds a record by its ID, so two sharing one, as after copying an entry by hand,
   would be edited and deleted together. */
function separateRecords(galleries) {
  const used = new Set();
  return galleries.map((gallery) => ({
    ...gallery,
    characters: gallery.characters.map((character) => {
      const unique = used.has(character.id) ? { ...character, id: crypto.randomUUID() } : character;
      used.add(unique.id);
      return unique;
    }),
  }));
}

/* Every other surface enforces the shared collection-name limit; a legacy or
   hand-edited archive must not smuggle in names the dock and commands reject.
   Shorten them on load instead of quarantining an otherwise valid archive. */
function capGalleryNames(galleries) {
  let capped = false;
  const used = new Set();
  const normalized = galleries.map((gallery) => {
    if (gallery.name.length <= MAX_COLLECTION_NAME_LENGTH && !capped) {
      used.add(gallery.name.toLowerCase());
      return gallery;
    }
    const base = gallery.name.slice(0, MAX_COLLECTION_NAME_LENGTH);
    let name = base;
    let suffix = 2;
    while (used.has(name.toLowerCase())) {
      const suffixText = ` (${suffix++})`;
      name = `${base.slice(0, MAX_COLLECTION_NAME_LENGTH - suffixText.length)}${suffixText}`;
    }
    capped ||= name !== gallery.name;
    used.add(name.toLowerCase());
    return name === gallery.name ? gallery : { ...gallery, name };
  });
  return { galleries: normalized, capped };
}

async function ensureArchive(directory, options = {}) {
  await fs.mkdir(path.join(directory, 'images'), { recursive: true });
  const file = path.join(directory, 'galleries.json');
  let source;
  try {
    source = await fs.readFile(file, 'utf8');
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
    const galleries = defaultGalleries();
    await writeArchiveFile(file, galleries);
    return { directory, file, galleries, warning: null, recoveryFile: null };
  }

  const recoveryFile = `${file}.corrupt-${Number(options.now?.() ?? Date.now())}`;
  let archive = null;
  try { archive = usableArchive(JSON.parse(source)); }
  catch { /* Unreadable JSON is quarantined below, like an archive with nothing usable. */ }
  if (!archive) {
    await fs.rename(file, recoveryFile);
    const galleries = defaultGalleries();
    await writeArchiveFile(file, galleries);
    return {
      directory,
      file,
      galleries,
      recoveryFile,
      warning: `The archive was unreadable. A recovery copy was saved as ${path.basename(recoveryFile)}.`,
    };
  }

  const { galleries, capped } = capGalleryNames(separateRecords(archive.galleries));
  const warnings = [];
  if (archive.damaged) {
    /* The next save would drop the damaged entries, so copy the original first. A failed
       copy must stop here instead of reaching that save without a recovery file. */
    await fs.copyFile(file, recoveryFile);
    await writeArchiveFile(file, galleries);
    warnings.push(`${archive.damaged} damaged ${archive.damaged === 1 ? 'entry' : 'entries'} could not be loaded. A recovery copy of the original archive was saved as ${path.basename(recoveryFile)}.`);
  }
  if (capped) warnings.push(`Collection names longer than ${MAX_COLLECTION_NAME_LENGTH} characters were shortened on load.`);
  return {
    directory,
    file,
    galleries,
    warning: warnings.join(' ') || null,
    recoveryFile: archive.damaged ? recoveryFile : null,
  };
}

async function saveArchive(directory, galleries) {
  if (!validArchive(galleries)) throw new Error('The archive must contain valid collections and character records.');
  await fs.mkdir(path.join(directory, 'images'), { recursive: true });
  const file = path.join(directory, 'galleries.json');
  await writeArchiveFile(file, galleries);
  return true;
}

module.exports = { ensureArchive, saveArchive };
