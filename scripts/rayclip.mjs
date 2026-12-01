import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
const mode = (process.argv[2] ?? process.env.RAYCLIP_MODE ?? 'user').toLowerCase();

if (!['agent', 'user'].includes(mode)) {
  console.error('Modo inválido. Use "agent" ou "user".');
  process.exit(2);
}

process.env.RAYCLIP_MODE = mode;
function run(command, args, options = {}) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn(command, args, {
      cwd: root,
      env: process.env,
      stdio: 'inherit',
      ...options,
    });
    child.once('error', reject);
    child.once('exit', (code, signal) => {
      if (signal) reject(new Error(`Processo encerrado pelo sinal ${signal}`));
      else resolvePromise(code ?? 1);
    });
  });
}

function runNpm(args) {
  if (process.env.npm_execpath) {
    return run(process.execPath, [process.env.npm_execpath, ...args]);
  }
  const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
  return run(npm, args, { shell: process.platform === 'win32' });
}

if (mode === 'agent') {
  console.log('[Rayclip] RAYCLIP_MODE=agent — iniciando Tauri + Vite para desenvolvimento.');
  process.exitCode = await runNpm(['run', 'app:dev']);
} else {
  const executable = resolve(root, 'src-tauri/target/release/rayclip.exe');
  if (!existsSync(executable)) {
    console.log('[Rayclip] RAYCLIP_MODE=user — Release ausente; compilando a versão independente.');
    const buildCode = await runNpm(['run', 'app:build']);
    if (buildCode !== 0) process.exit(buildCode);
    if (!existsSync(executable)) {
      console.error(`Build terminou, mas o executável não foi encontrado: ${executable}`);
      process.exit(1);
    }
  }

  console.log('[Rayclip] RAYCLIP_MODE=user — abrindo Release com frontend embutido (sem localhost).');
  process.exitCode = await run(executable, [], { cwd: root });
}
