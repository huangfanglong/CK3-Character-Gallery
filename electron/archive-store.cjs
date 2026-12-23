const crypto = require('node:crypto');
const fs = require('node:fs/promises');
const path = require('node:path');
const { MAX_COLLECTION_NAME_LENGTH } = require('./collection-rules.cjs');

const defaultGalleries = () => [{ name: 'Default', characters: [] }];

/* `beforeCommit` runs once the new file is complete, before it replaces the old one. */
async function writeArchiveFile(file, galleries, beforeCommit) {
  const temporary = `${file}.tmp`;
  try {
    await fs.writeFile(temporary, JSON.stringify(galleries, null, 2));
    if (beforeCommit) await beforeCommit();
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

/* A save replaces the archive, so a recovery copy of an older version would keep data
   the user just removed (or renamed away). Read the previous valid archive to tell the
   two apart. */
async function readArchiveFile(file) {
  try {
    const parsed = JSON.parse(await fs.readFile(file, 'utf8'));
    return validArchive(parsed) ? parsed : null;
  } catch { return null; }
}

function removesArchiveContent(previous, next) {
  const count = (values) => values.reduce((counts, value) => counts.set(value, (counts.get(value) || 0) + 1), new Map());
  const beforeNames = count(previous.map((gallery) => gallery.name));
  const afterNames = count(next.map((gallery) => gallery.name));
  const beforeIds = count(previous.flatMap((gallery) => gallery.characters.map((character) => character.id)));
  const afterIds = count(next.flatMap((gallery) => gallery.characters.map((character) => character.id)));
  return [...beforeNames].some(([name, amount]) => (afterNames.get(name) || 0) < amount)
    || [...beforeIds].some(([id, amount]) => (afterIds.get(id) || 0) < amount);
}

async function removeRecoveryCopies(file) {
  const prefix = `${path.basename(file)}.corrupt-`;
  const directory = path.dirname(file);
  const entries = await fs.readdir(directory, { withFileTypes: true });
  const copies = entries.filter((entry) => entry.isFile() && entry.name.startsWith(prefix) && /^\d+$/.test(entry.name.slice(prefix.length)));
  await Promise.all(copies.map((entry) => fs.unlink(path.join(directory, entry.name))));
  return copies.length;
}

/* The gallery shows these fields, sorts by them and searches in them. An object in place of
   text or a number stops the page, and the next save would drop anything in place of a list. */
const isPlain = (value) => typeof value !== 'object';
const FIELD_RULES = { title: isPlain, note: isPlain, created: isPlain, modified: isPlain, coverIndex: isPlain, tags: Array.isArray, images: Array.isArray };
const isTag = (tag) => tag !== null && isPlain(tag);
const isPortrait = (image) => typeof image === 'string' && Boolean(image);

/* One bad value must not cost the whole record. The archive and an exported collection are
   both files that other programs can change. */
function usableCharacter(source) {
  const character = { ...source };
  let damaged = false;
  for (const [field, valid] of Object.entries(FIELD_RULES)) {
    const value = character[field];
    if (value === undefined || value === null || valid(value)) continue;
    delete character[field];
    damaged = true;
  }
  const { tags, images } = character;
  if (tags) {
    character.tags = tags.filter(isTag).map(String);
    damaged ||= character.tags.length < tags.length;
  }
  if (images && !images.every(isPortrait)) {
    character.images = images.filter(isPortrait);
    /* The cover is a position in this list, so it moves up together with its portrait. */
    const cover = Number(character.coverIndex);
    character.coverIndex = images.filter((image, index) => index < cover && isPortrait(image)).length;
    damaged = true;
  }
  return { character, damaged };
}

/* One malformed entry must not hide every other character. Keep the usable collections and
   records. Count the lost entries and the incomplete characters, so that the caller can
   preserve the original and say what happened. */
function usableArchive(parsed) {
  if (!Array.isArray(parsed)) return null;
  /* Nothing is lost in an empty list, but the first character needs a collection. */
  if (!parsed.length) return { galleries: defaultGalleries(), lost: 0, incomplete: 0 };
  let lost = 0;
  let incomplete = 0;
  const keep = (entries, valid) => {
    const usable = entries.filter(valid);
    lost += entries.length - usable.length;
    return usable;
  };
  const galleries = keep(parsed, validCollection).map((gallery) => ({
    ...gallery,
    characters: keep(gallery.characters, validCharacter).map((entry) => {
      const { character, damaged } = usableCharacter(entry);
      if (damaged) incomplete += 1;
      return character;
    }),
  }));
  return galleries.length ? { galleries, lost, incomplete } : null;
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
  const { lost, incomplete } = archive;
  const damaged = Boolean(lost || incomplete);
  const warnings = [];
  if (damaged) {
    /* The next save would drop what is damaged, so copy the original first. A failed copy
       must stop here instead of reaching that save without a recovery file. */
    await fs.copyFile(file, recoveryFile);
    await writeArchiveFile(file, galleries);
    if (lost) warnings.push(`${lost} damaged ${lost === 1 ? 'entry' : 'entries'} could not be loaded.`);
    if (incomplete) warnings.push(incomplete === 1 ? '1 character was loaded without its damaged values.' : `${incomplete} characters were loaded without their damaged values.`);
    warnings.push(`A recovery copy of the original archive was saved as ${path.basename(recoveryFile)}.`);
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
    recoveryFile: damaged ? recoveryFile : null,
  };
}

async function saveArchive(directory, galleries) {
  if (!validArchive(galleries)) throw new Error('The archive must contain valid collections and character records.');
  await fs.mkdir(path.join(directory, 'images'), { recursive: true });
  const file = path.join(directory, 'galleries.json');
  const previous = await readArchiveFile(file);
  let recoveryCopiesRemoved = 0;
  /* Without a readable previous archive the save cannot tell what it removed, so do not
     leave older copies it might contain behind. */
  const removesContent = !previous || removesArchiveContent(previous, galleries);
  await writeArchiveFile(file, galleries, removesContent ? async () => {
    recoveryCopiesRemoved = await removeRecoveryCopies(file);
  } : null);
  return { recoveryCopiesRemoved };
}

module.exports = { ensureArchive, saveArchive, usableCharacter };
