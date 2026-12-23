/* Prints what the release page says about the current version: its section of CHANGELOG.md.
   Fails until package.json, package-lock.json and the changelog agree on that version, so a
   half-finished version bump shows up before it reaches main. */
const fs = require('node:fs');
const path = require('node:path');

const read = (file) => fs.readFileSync(path.join(__dirname, '..', file), 'utf8');
const { version } = JSON.parse(read('package.json'));
const lock = JSON.parse(read('package-lock.json'));
const problems = [];

if (lock.version !== version || lock.packages[''].version !== version) {
  problems.push(`package.json is at ${version}, but package-lock.json is not. Set both with: npm version ${version} --no-git-tag-version --allow-same-version`);
}

const sections = read('CHANGELOG.md').replace(/\r\n/g, '\n').split(/^## /m);
const section = sections.find((text) => text.startsWith(`[${version}]`));
const notes = section?.split('\n').slice(1).join('\n').trim();
if (!notes) problems.push(`CHANGELOG.md says nothing about ${version}. Add a section that starts with: ## [${version}]`);

if (problems.length) {
  console.error(problems.join('\n'));
  process.exit(1);
}
console.log(notes);
