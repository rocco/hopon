import { build } from 'vite';
import { staticServer } from './serve.mjs';

await build({ build: { watch: {} } });
const port = Number(process.env.PORT ?? 5173);
staticServer().listen(port, '127.0.0.1', () => console.log(`Hopon demo: http://localhost:${port} (rebuilds automatically; refresh to see changes)`));
