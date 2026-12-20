import { createServer } from 'node:http';
import { spawn, execFileSync } from 'node:child_process';
import { mkdtemp, readFile, writeFile, rm, chmod } from 'node:fs/promises';
import { parseEnv } from 'node:util';
import { tmpdir } from 'node:os';
import { resolve, join } from 'node:path';

// The browser tests exercise real HTTP, SQLite, the outbox, and SMTP into Mailpit.
// Only Cloudflare is replaced; no internet connection or real secrets are required.
const root = resolve('..');
const image = process.env.HOPON_TEST_IMAGE;
const widgetPort = process.env.HOPON_TEST_WIDGET_PORT ?? '15173';
const containerName = `hopon-browser-${process.pid}`;
const temporary = await mkdtemp(join(tmpdir(), 'hopon-browser-'));
const envFile = join(temporary, 'instance.env');
// Select only public example site and mail settings. Never load the operator's configuration.
const { SITE_NAME, CONSENT_VERSION, EMAIL_FROM, EMAIL_REPLY_TO, CONFIRMATION_SUBJECT } =
  parseEnv(await readFile(join(root, '.env.example'), 'utf8'));
const values = {
  APP_ENV: 'development',
  LISTEN_ADDR: image ? '0.0.0.0:8080' : '127.0.0.1:8080',
  PUBLIC_BASE_URL: 'http://localhost:8080',
  DATABASE_PATH: image ? '/test/test.sqlite' : join(temporary, 'test.sqlite'),
  SITE_NAME, CONSENT_VERSION,
  WEBSITE_URL: `http://localhost:${widgetPort}`,
  ALLOWED_ORIGINS: `http://localhost:${widgetPort},http://127.0.0.1:${widgetPort}`,
  TURNSTILE_HOSTNAMES: 'localhost,127.0.0.1',
  TURNSTILE_SITE_KEY: 'browser-test-site-key',
  TURNSTILE_SECRET_KEY: 'browser-test-secret',
  TURNSTILE_VERIFY_URL: image ? 'http://host.docker.internal:18081/verify' : 'http://127.0.0.1:18081/verify',
  SMTP_HOST: image ? 'mailpit' : '127.0.0.1', SMTP_PORT: '1025', SMTP_SECURITY: 'none',
  SMTP_USERNAME: '', SMTP_PASSWORD: '', RUST_LOG: 'hopon=info',
  EMAIL_FROM, EMAIL_REPLY_TO, CONFIRMATION_SUBJECT,
  CONFIRMATION_TEMPLATE_HTML: image ? '/app/templates/confirmation.html' : join(root, 'templates/confirmation.html'),
  CONFIRMATION_TEMPLATE_TEXT: image ? '/app/templates/confirmation.txt' : join(root, 'templates/confirmation.txt'),
  PAGE_TEMPLATE_DIR: image ? '/app/templates' : join(root, 'templates'),
  OUTBOX_POLL_SECONDS: '1', IP_LIMIT_PER_MINUTE: '100',
};
// Only throwaway test data and dummy credentials enter this directory. The container's
// default non-root user must be able to create its temporary SQLite files here.
if (image) await chmod(temporary, 0o777);
await writeFile(envFile, Object.entries(values).map(([key, value]) => `${key}=${JSON.stringify(value)}`).join('\n'), { mode: image ? 0o644 : 0o600 });
const binary = process.env.HOPON_BIN ?? join(root, 'target/debug/hopon');
function exportSubscribers() {
  if (image) return execFileSync('docker', ['exec', containerName, '/usr/local/bin/hopon', '--env-file', '/test/instance.env', 'export'], { encoding: 'utf8' });
  return execFileSync(binary, ['--env-file', envFile, 'export'], { encoding: 'utf8', env: { ...process.env, ...values } });
}
const spent = new Set();
const verification = createServer(async (request, response) => {
  if (request.url === '/export' && request.method === 'GET') {
    try { response.writeHead(200, { 'Content-Type': 'text/csv' }).end(exportSubscribers()); }
    catch { response.writeHead(500).end('Test export failed'); }
    return;
  }
  let body = '';
  for await (const chunk of request) body += chunk;
  const token = new URLSearchParams(body).get('response');
  const success = token && token.startsWith('browser-valid-') && !spent.has(token);
  if (success) spent.add(token);
  response.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify({ success: Boolean(success), hostname: 'localhost', action: 'newsletter_signup' }));
});
await new Promise(resolve => verification.listen(18081, image ? '0.0.0.0' : '127.0.0.1', resolve));
let child;
if (image) {
  const mailpitId = process.env.HOPON_MAILPIT_CONTAINER ?? execFileSync('docker', ['compose', '--project-directory', root, 'ps', '-q', 'mailpit'], { encoding: 'utf8' }).trim();
  if (!mailpitId) throw new Error('Start Mailpit with docker compose up -d mailpit before running browser tests.');
  const [mailpit] = JSON.parse(execFileSync('docker', ['inspect', mailpitId], { encoding: 'utf8' }));
  const network = Object.keys(mailpit.NetworkSettings.Networks)[0];
  const args = ['run', '--rm', '--name', containerName, '--network', network,
    '--publish', '127.0.0.1:8080:8080', '--read-only', '--cap-drop=ALL', '--security-opt=no-new-privileges',
    '--mount', `type=bind,source=${temporary},target=/test`];
  if (process.platform === 'linux') args.push('--add-host', 'host.docker.internal:host-gateway');
  args.push(image, '--env-file', '/test/instance.env');
  child = spawn('docker', args, { stdio: 'inherit' });
} else {
  child = spawn(binary, ['--env-file', envFile], { stdio: 'inherit', env: { ...process.env, ...values } });
}
let stopping = false;
async function stop(code = 0) {
  if (stopping) return;
  stopping = true;
  const exited = new Promise(resolve => child.once('exit', resolve));
  if (image) {
    try { execFileSync('docker', ['stop', '--time', '30', containerName], { stdio: 'ignore' }); }
    catch { child.kill('SIGTERM'); }
  } else child.kill('SIGTERM');
  await exited;
  verification.close();
  await rm(temporary, { recursive: true, force: true });
  process.exit(code);
}
process.on('SIGTERM', () => { void stop(); });
process.on('SIGINT', () => { void stop(); });
child.on('error', error => { console.error(error); verification.close(); process.exit(1); });
child.on('exit', code => { if (!stopping) { verification.close(); process.exit(code ?? 1); } });
