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

/* The gallery shows these fields, sorts by them and searches in them. An object in place of
   text or a number stops the page, and the next save would drop anything in place of a list. */
const isPlain = (value) => typeof value !== 'object';
const FIELD_RULES = { title: isPlain, note: isPlain, created: isPlain, modified: isPlain, tags: Array.isArray, images: Array.isArray };

/* One malformed entry must not hide every other character. Keep the usable collections,
   records and fields, and count what was left out so the caller can preserve the original. */
function usableArchive(parsed) {
  if (!Array.isArray(parsed)) return null;
  /* Nothing is lost in an empty list, but the first character needs a collection. */
  if (!parsed.length) return { galleries: defaultGalleries(), damaged: 0 };
  let damaged = 0;
  const keep = (entries, valid) => {
    const usable = entries.filter(valid);
    damaged += entries.length - usable.length;
    return usable;
  };
  const usableCharacter = (character) => {
    const usable = { ...character };
    for (const [field, valid] of Object.entries(FIELD_RULES)) {
      const value = usable[field];
      if (value === undefined || value === null || valid(value)) continue;
      delete usable[field];
      damaged += 1;
    }
    if (usable.tags) usable.tags = keep(usable.tags, (tag) => tag !== null && isPlain(tag)).map(String);
    return usable;
  };
  const galleries = keep(parsed, validCollection).map((gallery) => ({
    ...gallery,
    characters: keep(gallery.characters, validCharacter).map(usableCharacter),
  }));
  return damaged && !galleries.length ? null : { galleries, damaged };
}

/* The app finds a record by its ID, so two sharing one would be edited and deleted together.
   The import of version 1 kept IDs, and copying an entry by hand does the same. */
function separateRecords(galleries) {
  const used = new Set();
  let separated = false;
  const unique = galleries.map((gallery) => ({
    ...gallery,
    characters: gallery.characters.map((character) => {
      const id = used.has(character.id) ? crypto.randomUUID() : character.id;
      used.add(id);
      if (id === character.id) return character;
      separated = true;
      return { ...character, id };
    }),
  }));
  return { galleries: unique, separated };
}

/* Every other surface enforces the shared collection-name limit and finds a collection by
   its name. A legacy or hand-edited archive must not smuggle in names the dock and commands
   reject, or equal ones, of which only the first could be opened. Change them on load instead
   of quarantining an otherwise valid archive. */
function usableGalleryNames(galleries) {
  const shortened = galleries.map((gallery) => gallery.name.slice(0, MAX_COLLECTION_NAME_LENGTH));
  const taken = new Set(shortened.map((name) => name.toLowerCase()));
  const used = new Set();
  let capped = false;
  let renamed = '';
  const normalized = galleries.map((gallery, index) => {
    const base = shortened[index];
    let name = base;
    /* A new name must not take one that a later collection already has. */
    for (let suffix = 2; used.has(name) || (name !== base && taken.has(name.toLowerCase())); suffix += 1) {
      const suffixText = ` (${suffix})`;
      name = `${base.slice(0, MAX_COLLECTION_NAME_LENGTH - suffixText.length)}${suffixText}`;
    }
    used.add(name);
    taken.add(name.toLowerCase());
    if (gallery.name.length > MAX_COLLECTION_NAME_LENGTH) capped = true;
    else if (name !== gallery.name) renamed ||= name;
    return name === gallery.name ? gallery : { ...gallery, name };
  });
  return { galleries: normalized, capped, renamed };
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

  const records = separateRecords(archive.galleries);
  const { galleries, capped, renamed } = usableGalleryNames(records.galleries);
  const warnings = [];
  if (archive.damaged) {
    /* The next save would drop the damaged entries, so copy the original first. A failed
       copy must stop here instead of reaching that save without a recovery file. */
    await fs.copyFile(file, recoveryFile);
    await writeArchiveFile(file, galleries);
    warnings.push(`${archive.damaged} damaged ${archive.damaged === 1 ? 'entry' : 'entries'} could not be loaded. A recovery copy of the original archive was saved as ${path.basename(recoveryFile)}.`);
  } else if (records.separated || renamed) {
    /* Favorites and the dock remember IDs and names, so they must stay the same from now on.
       Nothing is left out here. A file that cannot be written now must not block the start. */
    try { await writeArchiveFile(file, galleries); }
    catch (error) { console.error('The repaired archive could not be saved yet:', error); }
  }
  if (capped) warnings.push(`Collection names longer than ${MAX_COLLECTION_NAME_LENGTH} characters were shortened on load.`);
  if (renamed) warnings.push(`Some collections had the same name and were renamed, for example to "${renamed}".`);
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
