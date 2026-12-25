// Static checks of the web interface and the player template.
import { spawnSync } from 'node:child_process';
import { readdir, readFile } from 'node:fs/promises';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const assetsRoot = join(root, 'web', 'assets');
const read = (...path) => readFile(join(root, ...path), 'utf8');

function fail(message) {
  console.error(`validation error: ${message}`);
  process.exitCode = 1;
}

function checkSyntax(name, source, type) {
  const result = spawnSync(process.execPath, ['--check', `--input-type=${type}`, '-'], { input: source, encoding: 'utf8' });
  if (result.status !== 0) fail(`${name}\n${result.stderr}`);
}

/** String literals of the `&[...]` list assigned to a Rust constant. */
function rustList(source, constant) {
  const list = source.match(new RegExp(`${constant}: &\\[&str\\] = &\\[([\\s\\S]*?)\\];`))?.[1];
  if (!list) fail(`the constant ${constant} was not found`);
  return [...(list ?? '').matchAll(/"([^"]+)"/g)].map((match) => match[1]);
}

const files = (await readdir(assetsRoot, { recursive: true })).map((path) => join(assetsRoot, path));
const scripts = new Map();
for (const path of files.filter((name) => name.endsWith('.js'))) scripts.set(path, await readFile(path, 'utf8'));
const styles = files.filter((path) => path.endsWith('.css'));

// Modules: syntax and imports.
for (const [path, source] of scripts) {
  const name = relative(root, path);
  checkSyntax(name, source, 'module');
  for (const match of source.matchAll(/(?:from\s+|import\()'(\.[^']+)'/g)) {
    if (!scripts.has(resolve(dirname(path), match[1]))) fail(`${name} imports missing module ${match[1]}`);
  }
}

for (const path of styles) {
  const source = (await readFile(path, 'utf8')).replaceAll(/\/\*[\s\S]*?\*\//g, '');
  if (source.split('{').length !== source.split('}').length) fail(`${relative(root, path)} has unbalanced braces`);
}

// Shell: markers of the server, linked assets and the content security policy.
const web = await read('src', 'http', 'web', 'mod.rs');
const shell = await read('web', 'shell.html');
for (const marker of [...rustList(web, 'SHELL_MARKERS'), 'id="app"', 'id="toasts"', 'data-sidebar', 'data-tabbar']) {
  if (!shell.includes(marker)) fail(`web/shell.html is missing ${marker}`);
}
for (const match of shell.matchAll(/\{\{ASSET_BASE\}\}\/([^"]+)"/g)) {
  if (!files.includes(join(assetsRoot, match[1]))) fail(`web/shell.html links missing asset ${match[1]}`);
}
if (/<script(?![^>]*(?:\ssrc=|type="application\/json"))[^>]*>/.test(shell)) fail('web/shell.html has an inline script, which its content security policy blocks');
if (/<style|\sstyle="/.test(shell)) fail('web/shell.html has inline styles, which its content security policy blocks');

// Icons used by the modules and the shell exist in the sprite.
const sprite = new Set([...shell.matchAll(/<symbol id="i-([a-z-]+)"/g)].map((match) => match[1]));
for (const [path, source] of scripts) {
  const references = [
    ...source.matchAll(/(?:icon|emptyState)\('([a-z-]+)'/g),
    ...source.matchAll(/\bitem\('[a-z_]+', '[^']+', '([a-z-]+)'/g),
  ];
  for (const [, name] of references) if (!sprite.has(name)) fail(`${relative(root, path)} uses missing icon "${name}"`);
}

// Pages and endpoints agree with the server.
const application = scripts.get(join(assetsRoot, 'app.js'));
for (const [, id] of web.matchAll(/page\("[^"]+", "[^"]+", "([a-z_]+)"\)/g)) {
  if (!new RegExp(`\\b${id}: \\(\\) => import`).test(application)) fail(`app.js does not register the page ${id}`);
}
const runtime = await read('src', 'http', 'web', 'runtime.rs');
const endpoints = new Set([...runtime.matchAll(/^ {4}([a-z_]+): String,$/gm)].map((match) => match[1]));
for (const [path, source] of scripts) {
  for (const [, name] of source.matchAll(/(?<!\/)\b(?:api|routes)\.([a-z_]+)/g)) {
    if (!endpoints.has(name)) fail(`${relative(root, path)} uses ${name}, which the server does not provide`);
  }
}

// Player: markers of the server and script syntax.
const player = await read('templates', 'player.html');
for (const marker of [...rustList(await read('src', 'http', 'playback', 'watch.rs'), 'PLAYER_MARKERS'), '<video']) {
  if (!player.includes(marker)) fail(`templates/player.html is missing ${marker}`);
}
const playerScripts = [...player.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((match) => match[1]);
if (playerScripts.length === 0) fail('templates/player.html has no player script');
playerScripts.forEach((source, index) => checkSyntax(`templates/player.html script ${index + 1}`, source, 'commonjs'));

if (!process.exitCode) {
  console.log(`validated ${scripts.size} JavaScript modules, ${styles.length} stylesheets, ${sprite.size} icons, the HTML shell and the player template`);
}
