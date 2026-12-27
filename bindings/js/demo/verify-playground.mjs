// Runs every example of the playground in a real browser, and holds what the
// page shows to what the package gives.
//
//   cd bindings/js/demo && npm install && node verify-playground.mjs [package]
//
// `package` is the folder of the package that the page is served, for
// `bindings/js/pkg`, which is where `pack.mjs` leaves it.
//
// ## What an example is held to
//
// It says at its end what it prints, and prints that. And it is run twice over
// the same build: here, in Node, with nothing between it and the package, and in
// the page as a person runs it, chosen from the list with Run pressed. What the
// page has printed, the pixels its canvases hold and the files it offers are the
// ones that came here. The pixels are read back off the canvases for the reason
// `verify.mjs` gives.
//
// What an example asks chance for is the same in both runs, since that is all
// that two runs of one may differ in.
//
// ## What the page is held to
//
// What is run is what the text says once it is edited; an error is shown with
// the line it comes from; Reset has the example back; a file that is handed to
// the page is found by its name. And nothing is asked of any other server.

import { createHash } from 'node:crypto';
import { readFile, readdir } from 'node:fs/promises';
import { createRequire } from 'node:module';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { isDeepStrictEqual } from 'node:util';

import { EXAMPLES } from './playground/examples.mjs';
import { attach } from './playground/stage.mjs';
import { serve } from './serve.mjs';

// As `require` finds it: beside this file, or wherever NODE_PATH says.
const { chromium } = createRequire(import.meta.url)('playwright');

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../../..');
const pkg = path.resolve(process.argv[2] ?? path.join(here, '../pkg'));

const { default: init, wasmFile } = await import(pathToFileURL(path.join(pkg, 'loader.mjs')));
await init({ module_or_path: await readFile(path.join(pkg, wasmFile())) });

/** Fills an array with bytes that are the same in every run. */
const chance = (array) => array.fill(7);
globalThis.crypto.getRandomValues = chance;

const digest = (bytes) => createHash('sha256').update(bytes).digest('hex');

function hold(right, what) {
  if (!right) throw new Error(what);
}

/** The lines that an example says it prints, which are the last of its file. */
function promised(text) {
  const [, lines] = text.split('\n// Prints:\n');
  hold(lines, 'the example does not say what it prints');
  return lines.trimEnd().split('\n').map((line) => line.replace(/^\/\/ ?/, '')).join('\n');
}

/** Runs an example here, and gives what it prints, draws and saves. */
async function given(text) {
  const own = { printed: '', drawn: [], saved: [] };
  attach({
    load: async (file) => new Uint8Array(await readFile(path.join(root, file))),
    print: (line) => { own.printed += `${line}\n`; },
    draw: ({ width, height, pixels }) => own.drawn.push([width, height, digest(pixels)]),
    save: (name, bytes) => own.saved.push([name, digest(bytes)]),
  });
  // What the page's import map does for it there.
  const names = {
    'tinker-pdf-js': path.join(pkg, 'loader.mjs'),
    playground: path.join(here, 'playground/stage.mjs'),
  };
  const module_ = text.replace(/ from '([^']+)'/g, (whole, name) => (
    names[name] ? ` from '${pathToFileURL(names[name])}'` : whole
  ));
  await import(`data:text/javascript;base64,${Buffer.from(module_).toString('base64')}`);
  return own;
}

/** What the page has printed, what its canvases hold and what it offers. */
function shown(page) {
  return page.evaluate(async () => {
    const digested = async (bytes) => {
      const own = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
      return [...own].map((byte) => byte.toString(16).padStart(2, '0')).join('');
    };
    const drawn = [...document.querySelectorAll('#drawn canvas')].map(async (canvas) => {
      const { width, height } = canvas;
      const { data } = canvas.getContext('2d').getImageData(0, 0, width, height);
      return [width, height, await digested(data)];
    });
    const saved = [...document.querySelectorAll('#saved a')].map(async (link) => {
      const file = await fetch(link.href);
      return [link.download, await digested(await file.arrayBuffer())];
    });
    return {
      printed: document.getElementById('printed').textContent,
      drawn: await Promise.all(drawn),
      saved: await Promise.all(saved),
    };
  });
}

/** Whether any canvas of the page has a pixel that is not white. */
function inked(page) {
  return page.evaluate(() => [...document.querySelectorAll('#drawn canvas')].some((canvas) => {
    const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
    return data.some((sample) => sample !== 255);
  }));
}

/** Presses Run, and gives the state the page ends in and what it says of it. */
async function run(page) {
  await page.click('#run');
  const over = () => ['done', 'failed'].includes(document.body.dataset.state);
  await page.waitForFunction(over, null, { timeout: 120_000 });
  return { state: await page.getAttribute('body', 'data-state'), said: await page.textContent('#status') };
}

/** Waits for the example that was chosen to be there. */
async function ready(page) {
  await page.waitForFunction(() => document.body.dataset.state !== 'loading');
  const said = await page.textContent('#status');
  hold(await page.getAttribute('body', 'data-state') === 'ready', said);
  return said;
}

async function choose(page, file) {
  await page.selectOption('#example', file);
  await ready(page);
}

async function verify(page, address) {
  // The list has every example there is, once.
  const files = (await readdir(path.join(here, 'examples'))).sort();
  const listed = EXAMPLES.map(({ file }) => file);
  hold(isDeepStrictEqual([...listed].sort(), files), `the list has ${listed}, the folder ${files}`);

  await page.goto(`${address}/bindings/js/demo/playground.html`);
  console.log(await ready(page));

  for (const file of files) {
    const text = await readFile(path.join(here, 'examples', file), 'utf8');
    const expected = await given(text);
    const printed = expected.printed.split('\n').map((line) => line.trimEnd()).join('\n').trimEnd();
    hold(printed === promised(text), `${file} prints\n${printed}\nand says\n${promised(text)}`);

    await choose(page, file);
    hold(await page.inputValue('#source') === text, `the page has another text for ${file}`);
    const { state, said } = await run(page);
    hold(state === 'done', `${file}: ${said}`);
    const own = await shown(page);
    hold(
      isDeepStrictEqual(own, expected),
      `${file} gives ${JSON.stringify(own)} in the page, and here ${JSON.stringify(expected)}`,
    );
    hold(own.drawn.length === 0 || await inked(page), `${file} draws nothing that can be seen`);
    console.log(`${file}: ${own.drawn.length} drawn, ${own.saved.length} saved, ${said}`);
  }

  // An example that is edited runs as it is edited.
  await choose(page, 'draw-a-page.mjs');
  const text = await page.inputValue('#source');
  const line = text.split('\n').findIndex((own) => own.startsWith('print(doc.pageText(0)')) + 1;
  await page.fill('#source', text.replace('print(doc.pageText(0)', 'print(doc.pageText(1)'));
  hold((await run(page)).state === 'done', 'the edited example did not run');
  const { printed, drawn } = await shown(page);
  hold(printed.startsWith('Tinker fixture, page 2 of 3\n'), `the edited example printed ${printed}`);

  // One that goes wrong says how and where, and what it gave before that stays.
  await page.fill('#source', text.replace('print(doc.pageText(0)', 'doc.renderPage(9, 1); print(doc.pageText(0)'));
  const wrong = await run(page);
  hold(wrong.state === 'failed', 'a page that is not there was drawn');
  hold(wrong.said === `line ${line}: Error: no such page`, `the error reads ${wrong.said}`);
  hold((await shown(page)).printed === '', 'what the last run printed is still there');

  // Its own text comes back.
  await page.click('#reset');
  await ready(page);
  hold(await page.inputValue('#source') === text, 'Reset did not bring the example back');
  hold((await run(page)).state === 'done', 'the example did not run again');
  hold(isDeepStrictEqual((await shown(page)).drawn, drawn), 'the example drew something else');

  // A file of one's own is found by its name.
  await page.setInputFiles('#own', path.join(root, 'testdata/annotations.pdf'));
  await page.fill('#source', text.replace('testdata/simple-text.pdf', 'annotations.pdf'));
  hold((await run(page)).state === 'done', 'the file that was handed over was not found');
  const { printed: handed } = await shown(page);
  hold(handed.startsWith('The figures are overleaf\n'), `the file handed over reads ${handed}`);
}

const { server, address } = await serve({ '/': root, '/bindings/js/pkg/': pkg });
// CHROMIUM names a browser to use where Playwright has none of its own.
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
let failure = null;
try {
  const page = await browser.newPage();
  await page.addInitScript(() => {
    crypto.getRandomValues = (array) => array.fill(7);
  });
  const problems = [];
  page.on('pageerror', (error) => problems.push(String(error)));
  page.on('console', (message) => {
    if (message.type() === 'error' && !message.location().url.endsWith('/favicon.ico')) {
      problems.push(message.text());
    }
  });
  page.on('request', (request) => {
    const url = request.url();
    if (!url.startsWith(`${address}/`) && !url.startsWith('blob:')) problems.push(`it asked for ${url}`);
  });

  await verify(page, address);
  hold(problems.length === 0, `the page reported: ${problems.join('; ')}`);
  console.log(`PLAYGROUND: RAN, ${EXAMPLES.length} examples, each as the package gives it`);
} catch (error) {
  failure = error;
} finally {
  await browser.close();
  server.close();
}

if (failure) {
  console.error(String(failure));
  process.exit(1);
}
