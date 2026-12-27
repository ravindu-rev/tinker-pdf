// The playground's page: the list of the examples, the text that is edited,
// and what running it gives.
//
// The text is run as the module it is, through a URL of its own: `import` of
// that takes the page's import map with it, so an example says where the
// package comes from as any module does. Each run is a new module, and what the
// last one gave is cleared.
//
// `document.body.dataset.state` says where the page is: `loading`, `ready`,
// `running`, `done` or `failed`. `verify-playground.mjs` waits on it.

import init, { version } from 'tinker-pdf-js';
import { attach } from 'playground';

import { EXAMPLES } from './examples.mjs';

// This file is four below the root of the repository, which has the documents.
const ROOT = new URL('../../../../', import.meta.url);

const at = (id) => document.getElementById(id);
const [example, source, own] = [at('example'), at('source'), at('own')];
const [run, reset] = [at('run'), at('reset')];
const [printed, drawn, saved] = [at('printed'), at('drawn'), at('saved')];

/** Each example's text, as it was left. */
const texts = new Map();
/** The files that were handed to the page, by their names. */
const files = new Map();
/** The URLs of what was saved, which are let go when it is cleared. */
let offered = [];

/** Whether an example is being brought or run, when no other is run. */
const busy = () => ['loading', 'running'].includes(document.body.dataset.state);

function say(state, text) {
  document.body.dataset.state = state;
  at('status').textContent = text;
  // A button that is `disabled` would lose the keyboard's focus.
  for (const button of [run, reset]) button.setAttribute('aria-disabled', busy());
  example.disabled = state === 'running';
}

/** Shows the part of the page that `element` is in. */
function show(element) {
  element.parentElement.dataset.empty = 'false';
}

function clear() {
  offered.forEach((url) => URL.revokeObjectURL(url));
  offered = [];
  for (const element of [printed, drawn, saved]) {
    element.replaceChildren();
    element.parentElement.dataset.empty = 'true';
  }
}

async function fetched(path) {
  const response = await fetch(new URL(path, ROOT));
  if (!response.ok) {
    throw new Error(`no ${path} here (${response.status}): serve the root of the repository`);
  }
  return response;
}

attach({
  async load(path) {
    const handed = files.get(path);
    const from = handed ?? (await fetched(path));
    return new Uint8Array(await from.arrayBuffer());
  },
  print(line) {
    printed.append(`${line}\n`);
    show(printed);
  },
  draw({ width, height, pixels, caption }) {
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    // Eight bits each of red, green, blue and alpha, which is what ImageData has.
    const image = new ImageData(new Uint8ClampedArray(pixels), width, height);
    canvas.getContext('2d').putImageData(image, 0, 0);
    const figure = document.createElement('figure');
    const said = document.createElement('figcaption');
    said.textContent = [caption, `${width} × ${height}`].filter(Boolean).join(', ');
    figure.append(canvas, said);
    drawn.append(figure);
    show(drawn);
  },
  save(name, bytes) {
    const url = URL.createObjectURL(new Blob([bytes], { type: 'application/pdf' }));
    offered.push(url);
    const link = document.createElement('a');
    link.href = url;
    link.download = name;
    link.textContent = name;
    const item = document.createElement('li');
    item.append(link, `, ${bytes.length} bytes`);
    saved.append(item);
    show(saved);
  },
});

// An error of the package's is made inside the engine, whose calls are more than
// the ten a browser lists: with these, the line of the example is among them.
Error.stackTraceLimit = 100;

/** What went wrong, and the line of the example where it did. */
function reported(error, url) {
  const stack = String(error?.stack ?? '');
  const line = stack.split(`${url}:`)[1]?.match(/^\d+/)?.[0];
  return `${line ? `line ${line}: ` : ''}${error}`;
}

/** Runs what the text area says. */
async function perform() {
  if (busy()) return;
  clear();
  say('running', 'running…');
  const module_ = new Blob([source.value], { type: 'text/javascript' });
  const url = URL.createObjectURL(module_);
  try {
    // The engine is there already, unless it did not load before.
    await init();
    const started = performance.now();
    await import(url);
    say('done', `done in ${Math.round(performance.now() - started)} ms`);
  } catch (error) {
    say('failed', reported(error, url));
  } finally {
    URL.revokeObjectURL(url);
  }
}

/** Puts the example that is chosen into the text area, as it was left. */
async function choose() {
  clear();
  say('loading', 'loading…');
  const file = example.value;
  try {
    if (!texts.has(file)) {
      const response = await fetched(`bindings/js/demo/examples/${file}`);
      texts.set(file, await response.text());
    }
    await init();
    // Another may have been chosen meanwhile.
    if (file !== example.value) return;
    source.value = texts.get(file);
    source.scrollTo(0, 0);
    say('ready', `engine ${version()}, ready`);
  } catch (error) {
    say('failed', String(error));
  }
}

example.append(...EXAMPLES.map(({ file, title }) => new Option(title, file)));
example.addEventListener('change', () => {
  history.replaceState(null, '', `#${example.value.replace(/\.mjs$/, '')}`);
  choose();
});
source.addEventListener('input', () => {
  texts.set(example.value, source.value);
});
source.addEventListener('keydown', (event) => {
  if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
    event.preventDefault();
    perform();
  }
});
run.addEventListener('click', perform);
reset.addEventListener('click', () => {
  if (busy()) return;
  texts.delete(example.value);
  choose();
});
own.addEventListener('change', () => {
  for (const file of own.files) files.set(file.name, file);
});

// `playground.html#fill-a-form` is that example.
const named = `${location.hash.slice(1)}.mjs`;
if (EXAMPLES.some(({ file }) => file === named)) example.value = named;
choose();
