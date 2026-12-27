// The server of files that `verify.mjs` and `verify-playground.mjs` open their
// pages from. A page that loads modules and a `.wasm` cannot be a `file:` URL,
// since browsers fetch neither from one, so it is served, which is also how
// anybody would run it.

import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import path from 'node:path';

const TYPES = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  // The package's entry, `loader.mjs`: a module script must come as script.
  '.mjs': 'text/javascript',
  '.wasm': 'application/wasm',
  '.ts': 'text/plain',
};

/**
 * Serves `folders`, each under the path it is named by, to this machine alone.
 * Where one path is the start of another, the longer has what is under it.
 * Gives the server and the address that the paths are under.
 */
export async function serve(folders) {
  const paths = Object.keys(folders).sort((a, b) => b.length - a.length);
  const server = createServer(async (request, response) => {
    const asked = decodeURIComponent(new URL(request.url, 'http://localhost').pathname);
    const under = paths.find((own) => asked.startsWith(own));
    const folder = under && path.resolve(folders[under]);
    const file = folder && path.join(folder, asked.slice(under.length));
    // Nothing outside the folder, which matters because this serves from inside
    // a checkout.
    if (!file || (file !== folder && !file.startsWith(folder + path.sep))) {
      response.writeHead(403).end();
      return;
    }
    const own = asked.endsWith('/') ? path.join(file, 'index.html') : file;
    try {
      const body = await readFile(own);
      const type = TYPES[path.extname(own)] ?? 'application/octet-stream';
      response.writeHead(200, { 'content-type': type }).end(body);
    } catch {
      response.writeHead(404).end();
    }
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  return { server, address: `http://127.0.0.1:${server.address().port}` };
}
