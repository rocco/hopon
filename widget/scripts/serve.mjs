import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { resolve, sep, extname } from 'node:path';
import { pathToFileURL } from 'node:url';

export function staticServer(root = fileURLToPath(new URL('../dist/', import.meta.url))) {
  const base = resolve(root);
  return createServer(async (request, response) => {
    let decoded;
    try { decoded = decodeURIComponent(new URL(request.url ?? '/', 'http://localhost').pathname); }
    catch { response.writeHead(400).end(); return; }
    const file = resolve(base, `.${decoded === '/' ? '/demo.html' : decoded}`);
    if (!file.startsWith(`${base}${sep}`)) { response.writeHead(403).end(); return; }
    try {
      const data = await readFile(file);
      const type = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8' }[extname(file)] ?? 'application/octet-stream';
      response.writeHead(200, { 'Content-Type': type, 'Cache-Control': 'no-store' }).end(data);
    } catch { response.writeHead(404).end('Not found'); }
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const port = Number(process.env.PORT ?? 5173);
  staticServer().listen(port, process.env.DEMO_BIND ?? '127.0.0.1', () => console.log(`Hopon demo: http://localhost:${port}`));
}
