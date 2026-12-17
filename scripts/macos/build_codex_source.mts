// Build the exact reviewed upstream commit with its native package builder.
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { createReadStream, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export type SourceLock = {
  version: string;
  upstreamCommit: string;
  source: { url: string; sha256: string };
  targets: Record<string, { schemaSha256: string }>;
};

export async function digest(path: string): Promise<string> {
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest('hex');
}

export function validateSource(lock: SourceLock): void {
  // The Code Mode host embeds CARGO_PKG_VERSION. A build path can disappear
  // during optimization, so the version must carry the complete source identity.
  if (!/^[0-9a-f]{40}$/.test(lock.upstreamCommit)
      || !lock.version.endsWith(`+decodex.${lock.upstreamCommit}`)
      || lock.version.startsWith('0.0.0+')
      || !/^[0-9a-f]{64}$/.test(lock.source.sha256)
      || lock.source.url !== `https://codeload.github.com/openai/codex/tar.gz/${lock.upstreamCommit}`) {
    throw new Error('Expected a reviewed compatible version, official Codex source commit and archive digest.');
  }
}

export function extractSourceArchive(archive: string, source: string): void {
  // Refresh mtimes so Cargo cannot reuse artifacts from an older source tree.
  rmSync(source, { recursive: true, force: true });
  mkdirSync(source);
  execFileSync('tar', ['-xmzf', archive, '--strip-components=1', '-C', source]);
}

// Use the official sandboxed release pair for the locked crate. Without both
// inputs the upstream package builder needs Bazel to compile V8 locally.
export async function sandboxedV8(source: string, cache: string) {
  const version = execFileSync('python3', ['-B', join(source, '.github/scripts/rusty_v8_bazel.py'),
    'resolved-v8-crate-version'], { encoding: 'utf8' }).trim();
  const manifest = join(source, 'third_party/v8', `rusty_v8_${version.replaceAll('.', '_')}.sha256`);
  const pins = new Map(readFileSync(manifest, 'utf8').trim().split('\n').map(line => {
    const [hash, name] = line.split(/\s+/);
    return [name, hash] as const;
  }));
  async function asset(name: string) {
    const hash = pins.get(name);
    if (!hash) throw new Error(`Missing Codex V8 checksum for ${name}`);
    const path = join(cache, name);
    if (existsSync(path) && await digest(path) === hash) return path;
    const response = await fetch(`https://github.com/openai/codex/releases/download/rusty-v8-v${version}/${name}`);
    if (!response.ok) throw new Error(`Could not download ${name} (HTTP ${response.status}).`);
    const bytes = await response.bytes();
    if (createHash('sha256').update(bytes).digest('hex') !== hash) throw new Error(`Codex V8 checksum mismatch for ${name}`);
    writeFileSync(path, bytes);
    return path;
  }
  const profile = 'ptrcomp_sandbox_release_aarch64-apple-darwin';
  const archive = `librusty_v8_${profile}.a.gz`;
  return {
    RUSTY_V8_ARCHIVE: await asset(archive),
    RUSTY_V8_ARCHIVE_SHA256: pins.get(archive),
    RUSTY_V8_SRC_BINDING_PATH: await asset(`src_binding_${profile}.rs`),
  };
}

export async function buildSource(root: string, lock: SourceLock, runtime: string, identity: string): Promise<void> {
  validateSource(lock);
  if (!identity || identity === '-') throw new Error('Source runtime requires the app signing identity.');
  const cache = join(root, 'target/codex-source', lock.upstreamCommit);
  mkdirSync(cache, { recursive: true });
  const archive = join(cache, 'source.tar.gz');
  const requirement = join(cache, 'source-requirement.json');
  writeFileSync(requirement, JSON.stringify(lock));
  execFileSync('cargo', ['+stable', 'run', '--locked', '--quiet', '-p', 'decodex-components', '--',
    'source', requirement, archive], { cwd: root, stdio: 'inherit' });
  const source = join(cache, 'source');
  // Recreate only this script's source cache; never trust edits left in an extracted tree.
  extractSourceArchive(archive, source);
  // Upstream main resets its workspace to 0.0.0. Build with the reviewed compatible
  // release version; native model discovery uses this version as a capability input.
  execFileSync('python3', [join(root, 'scripts/macos/version_codex_source.py'), source, lock.version],
    { cwd: root, stdio: 'inherit' });
  const cargo = join(cache, 'cargo-stable-locked');
  writeFileSync(cargo, '#!/bin/sh\nexec cargo +stable "$@" --locked\n', { mode: 0o700 });
  const packageDir = join(cache, 'package');
  const lockPath = join(source, 'codex-rs/Cargo.lock');
  const cargoLockDigest = await digest(lockPath);
  execFileSync('python3', [join(source, 'scripts/build_codex_package.py'),
    '--target', 'aarch64-apple-darwin', '--cargo', cargo, '--cargo-profile', 'release',
    '--package-dir', packageDir, '--force'], {
    cwd: source,
    env: { ...process.env, ...await sandboxedV8(source, cache),
      CODEX_REPO_ROOT: source, CARGO_TARGET_DIR: join(cache, 'build'),
      STABLE_GIT_COMMIT: lock.upstreamCommit, GIT_CEILING_DIRECTORIES: cache },
    stdio: 'inherit',
  });
  if (await digest(lockPath) !== cargoLockDigest) throw new Error('The source build changed the upstream Cargo lock.');
  const metadata = JSON.parse(readFileSync(join(packageDir, 'codex-package.json'), 'utf8'));
  if (metadata.version !== lock.version || metadata.target !== 'aarch64-apple-darwin'
      || metadata.variant !== 'codex' || metadata.layoutVersion !== 1
      || metadata.execServer !== 'bin/codex-exec-server') {
    throw new Error('Built Codex package identity mismatch.');
  }
  rmSync(runtime, { recursive: true, force: true });
  mkdirSync(runtime, { recursive: true });
  execFileSync('ditto', [packageDir, runtime]);
  const app = join(runtime, 'CodexCLI.app');
  const contents = join(app, 'Contents');
  mkdirSync(join(contents, 'MacOS'), { recursive: true });
  renameSync(join(runtime, 'bin/codex'), join(contents, 'MacOS/codex'));
  writeFileSync(join(contents, 'Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>box.acg.decodex.codex-runtime</string>
<key>CFBundleExecutable</key><string>codex</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>${lock.version}</string>
</dict></plist>\n`);
  // Use the upstream launcher contract so existing native-image validation still applies.
  const provisioned = readFileSync(join(source, '.github/scripts/macos-signing/provisioned_macos_cli_package.py'), 'utf8');
  const launcher = provisioned.match(/LAUNCHER = """([\s\S]*?)"""/)?.[1];
  if (!launcher) throw new Error('Upstream package launcher contract is missing.');
  writeFileSync(join(runtime, 'bin/codex'), launcher, { mode: 0o755 });
  const signing = join(source, '.github/scripts/macos-signing');
  for (const [path, id, entitlements] of [
    [join(runtime, 'bin/codex-code-mode-host'), 'box.acg.decodex.codex-code-mode-host', join(signing, 'codex-code-mode-host.entitlements.plist')],
    [join(runtime, 'bin/codex-exec-server'), 'box.acg.decodex.codex-exec-server', join(signing, 'codex-exec-server.entitlements.plist')],
    [join(runtime, 'codex-path/rg'), 'box.acg.decodex.rg', ''],
    [app, 'box.acg.decodex.codex-runtime', join(signing, 'codex.entitlements.plist')],
  ]) {
    execFileSync('codesign', ['--force', '--options', 'runtime', '--timestamp=none', '--sign', identity,
      '--identifier', id, ...(entitlements ? ['--entitlements', entitlements] : []), path], { stdio: 'inherit' });
    execFileSync('codesign', ['--verify', '--strict', path], { stdio: 'inherit' });
  }
}
