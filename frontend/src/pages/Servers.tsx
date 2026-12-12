import { useEffect, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Download, Lock, Play, RefreshCw, RotateCw, Square, Trash2, Wifi } from 'lucide-react';
import { api, getPowerStatus, isNativeWebForge, openBatterySettings, requestIgnoreBatteryOptimizations } from '../lib/api';
import { formatDateTime, formatUptime } from '../lib/format';
import { isPhpProject } from '../lib/php';
import type { CreateServerBody, HttpsCertExport, LanTestResult, PhpRuntimeInfo, PhpVersionInfo, Project, RuntimeInfo, ServerEngine, ServerInstance, ValidateConfigResult } from '../lib/types';
import { Card, EmptyBox, ErrorBox, SkeletonRows, StatusPill, btnGhost, btnPrimary, inputCls } from '../components/ui';
import { RuntimePanel } from '../components/RuntimePanel';
import { PhpManager } from '../components/PhpManager';

export const ENGINE_LABELS: Record<ServerEngine, string> = {
  static: 'WebForge Static Server',
  php: 'PHP built-in server',
  caddy: 'Caddy',
  nginx: 'Nginx',
  apache: 'Apache',
  python: 'Python',
  node: 'Node.js',
};

const WEB_SERVER_ENGINES: ServerEngine[] = ['caddy', 'nginx', 'apache'];

const PYTHON_FRAMEWORKS = new Set(['Flask', 'Django', 'FastAPI', 'Python', 'Bottle', 'Pyramid']);
const NODE_FRAMEWORKS = new Set(['Express', 'React', 'React + Vite', 'Vite', 'Next.js', 'Nuxt', 'Vue', 'Angular', 'Svelte', 'Node.js', 'NestJS']);

/** True bila proyek terdeteksi Python dari data deteksi Core. */
export function isPythonProject(project: Project | null | undefined): boolean {
  const fw = project?.framework;
  if (!fw) return false;
  return fw.language === 'Python' || fw.recommended_runtime === 'python' || PYTHON_FRAMEWORKS.has(fw.framework)
    || fw.detected_files.some((f) => ['requirements.txt', 'pyproject.toml', 'manage.py'].includes(f));
}

/** True bila proyek terdeteksi Node.js dari data deteksi Core. */
export function isNodeProject(project: Project | null | undefined): boolean {
  const fw = project?.framework;
  if (!fw) return false;
  return ['JavaScript', 'TypeScript', 'Node.js', 'Node'].includes(fw.language)
    || fw.recommended_runtime === 'node' || NODE_FRAMEWORKS.has(fw.framework)
    || fw.detected_files.includes('package.json');
}

/** Engine yang relevan untuk proyek terpilih, sebelum filter ketersediaan runtime. */
export function relevantEngines(project: Project | null): ServerEngine[] {
  if (!project) return ['static'];
  const engines: ServerEngine[] = ['static'];
  if (isPhpProject(project)) engines.push('php');
  engines.push(...WEB_SERVER_ENGINES);
  if (isPythonProject(project)) engines.push('python');
  if (isNodeProject(project)) engines.push('node');
  return engines;
}

function runtimeAvailable(runtimes: RuntimeInfo[], id: string): boolean {
  return runtimes.some((r) => r.id === id && r.available);
}

/** Engine relevan yang runtime-nya benar-benar tersedia. Static selalu tersedia (in-process). */
export function availableEngines(project: Project | null, runtimes: RuntimeInfo[]): ServerEngine[] {
  return relevantEngines(project).filter((e) => e === 'static' || runtimeAvailable(runtimes, e));
}

function errMsg(e: unknown): string {
  return e instanceof Error ? e.message : 'Operasi gagal';
}

/** Daftar versi PHP dari info Core; fallback jujur untuk respons lama satu versi. */
export function phpVersionOptions(info: PhpRuntimeInfo | undefined): PhpVersionInfo[] {
  if (!info) return [];
  if (info.versions && info.versions.length > 0) return info.versions;
  if (!info.available) return [];
  const legacy = info.selected_version ?? (info.version ? info.version.split('.').slice(0, 2).join('.') : '8.3');
  return [{
    version: legacy,
    patch_version: info.version,
    available: true,
    fpm_available: false,
    extensions: info.extensions,
    binary_path: info.binary_path,
    fpm_binary_path: null,
    error: null,
  }];
}

/** Versi PHP default: pilihan proyek, lalu rekomendasi framework, lalu pilihan Core. */
export function resolveDefaultPhpVersion(project: Project | null, info: PhpRuntimeInfo | undefined): string {
  const options = phpVersionOptions(info);
  const candidates = [
    project?.php_version ?? null,
    project?.framework?.recommended_php_version ?? null,
    info?.selected_version ?? null,
    options.find((v) => v.available)?.version ?? null,
    options[0]?.version ?? null,
  ];
  for (const c of candidates) {
    if (c && options.some((v) => v.version === c)) return c;
  }
  return candidates.find((c) => !!c) ?? '';
}

function ServerConfigPanel({ server, onError }: { server: ServerInstance; onError: (m: string) => void }) {
  const qc = useQueryClient();
  const cfg = useQuery({ queryKey: ['server-config', server.id], queryFn: () => api.serverConfig(server.id) });
  const [text, setText] = useState('');
  const [validation, setValidation] = useState<ValidateConfigResult | null>(null);
  const [notice, setNotice] = useState('');

  useEffect(() => {
    if (cfg.data) setText(cfg.data.config_text);
  }, [cfg.data]);

  const save = useMutation({
    mutationFn: () => api.putServerConfig(server.id, text),
    onSuccess: () => {
      setNotice('Konfigurasi tersimpan.');
      onError('');
      void qc.invalidateQueries({ queryKey: ['server-config', server.id] });
      void qc.invalidateQueries({ queryKey: ['servers'] });
    },
    onError: (e) => onError(errMsg(e)),
  });
  const validate = useMutation({
    mutationFn: () => api.validateServerConfig(server.id, text),
    onSuccess: (r) => { setValidation(r); onError(''); },
    onError: (e) => onError(errMsg(e)),
  });
  const reload = useMutation({
    mutationFn: () => api.reloadServer(server.id),
    onSuccess: () => {
      setNotice('Server dimuat ulang (reload).');
      onError('');
      void qc.invalidateQueries({ queryKey: ['servers'] });
    },
    onError: (e) => onError(errMsg(e)),
  });

  return (
    <div className="mt-3 rounded-lg border border-slate-200 dark:border-slate-700 p-3 space-y-2">
      <p className="font-medium text-sm">Konfigurasi</p>
      {notice && <div className="rounded-lg bg-success/10 border border-success/40 text-sm px-3 py-2">{notice}</div>}
      {cfg.isLoading ? <SkeletonRows rows={2} /> : cfg.isError ? (
        <ErrorBox message={cfg.error instanceof Error ? cfg.error.message : 'Gagal memuat konfigurasi.'} />
      ) : cfg.data ? (
        <>
          <p className="text-xs text-slate-600 dark:text-slate-400 break-all">Path konfigurasi: <span className="font-mono">{cfg.data.config_path}</span></p>
          <textarea
            aria-label="Konfigurasi server"
            className={`${inputCls} font-mono`}
            rows={8}
            value={text}
            readOnly={!cfg.data.editable}
            onChange={(e) => setText(e.target.value)}
          />
          {!cfg.data.editable && (
            <p className="text-xs text-slate-600 dark:text-slate-400">Konfigurasi ini tidak dapat diedit dari aplikasi (Core menandainya read-only). Kamu tetap dapat memvalidasinya.</p>
          )}
          <div className="flex flex-wrap gap-2">
            <button type="button" className={btnGhost} disabled={cfg.isFetching}
              onClick={() => { setValidation(null); setNotice(''); void cfg.refetch(); }}>
              <RefreshCw size={14} /> {cfg.isFetching ? 'Memuat…' : 'Muat Ulang Konfigurasi'}
            </button>
            {cfg.data.editable && (
              <button type="button" className={btnPrimary} disabled={save.isPending} onClick={() => save.mutate()}>
                {save.isPending ? 'Menyimpan…' : 'Simpan'}
              </button>
            )}
            <button type="button" className={btnGhost} disabled={validate.isPending} onClick={() => validate.mutate()}>
              {validate.isPending ? 'Memvalidasi…' : 'Validasi'}
            </button>
            {(server.status === 'running' || server.status === 'degraded') && (
              <button type="button" className={btnGhost} disabled={reload.isPending} onClick={() => reload.mutate()}>
                <RefreshCw size={14} /> {reload.isPending ? 'Memuat ulang…' : 'Reload'}
              </button>
            )}
          </div>
          {validation && (
            <div className={`rounded-lg border px-3 py-2 ${validation.valid ? 'bg-success/10 border-success/40' : 'bg-danger/10 border-danger/40'}`}>
              <p className={`text-sm font-medium ${validation.valid ? 'text-success' : 'text-danger'}`}>
                {validation.valid ? 'Konfigurasi valid.' : 'Konfigurasi tidak valid.'}
              </p>
              {validation.output && <pre className="text-xs font-mono whitespace-pre-wrap break-all mt-1">{validation.output}</pre>}
            </div>
          )}
          {cfg.data.generated_config && (
            <details>
              <summary className="text-xs text-slate-600 dark:text-slate-400 cursor-pointer">Konfigurasi hasil generate Core</summary>
              <pre className="text-xs font-mono whitespace-pre-wrap break-all mt-1 rounded-lg bg-slate-50 dark:bg-darkbg p-2">{cfg.data.generated_config}</pre>
            </details>
          )}
        </>
      ) : null}
    </div>
  );
}

/** Panel edit document root + HTTPS lokal untuk server yang sudah dibuat. */
export function ServerSettingsPanel({ server, onError }: { server: ServerInstance; onError: (m: string) => void }) {
  const qc = useQueryClient();
  const running = server.status === 'running' || server.status === 'degraded';
  const [docRoot, setDocRoot] = useState(server.pending_document_root ?? server.document_root);
  const [httpsEnabled, setHttpsEnabled] = useState(!!server.https_enabled);
  const [httpsPort, setHttpsPort] = useState(
    server.https_port ? String(server.https_port) : String(server.port + 443 <= 65535 ? server.port + 443 : server.port - 443),
  );
  const [notice, setNotice] = useState('');
  const [certExport, setCertExport] = useState<HttpsCertExport | null>(null);

  useEffect(() => {
    setDocRoot(server.pending_document_root ?? server.document_root);
  }, [server.document_root, server.pending_document_root]);
  useEffect(() => {
    setHttpsEnabled(!!server.https_enabled);
    if (server.https_port) setHttpsPort(String(server.https_port));
  }, [server.https_enabled, server.https_port]);

  const invalidate = () => { void qc.invalidateQueries({ queryKey: ['servers'] }); };
  const saveDocRoot = useMutation({
    mutationFn: () => api.putDocumentRoot(server.id, docRoot.trim() || '.'),
    onSuccess: (updated) => {
      onError('');
      setNotice(updated.pending_document_root
        ? `Document root baru '${updated.pending_document_root}' tersimpan dan berlaku setelah server di-restart. Server yang berjalan tetap memakai '${updated.document_root}'.`
        : `Document root diubah ke '${updated.document_root}'.`);
      invalidate();
    },
    onError: (e) => onError(errMsg(e)),
  });
  const httpsPortNum = Number(httpsPort);
  const httpsPortValid = Number.isInteger(httpsPortNum) && httpsPortNum >= 1024 && httpsPortNum <= 65535 && httpsPortNum !== server.port;
  const saveHttps = useMutation({
    mutationFn: () => api.putHttps(server.id, httpsEnabled, httpsEnabled ? httpsPortNum : null),
    onSuccess: (updated) => {
      onError('');
      setNotice(updated.https_enabled
        ? running
          ? `HTTPS lokal aktif sekarang di port ${updated.https_port}. Buka ${updated.https_url_lan ?? updated.https_url_local ?? ''} — browser menampilkan peringatan sertifikat self-signed sampai sertifikat CA lokal dipasang/dipercaya manual.`
          : `HTTPS lokal diaktifkan di port ${updated.https_port} dan menyala saat server di-start.`
        : 'HTTPS lokal dinonaktifkan.');
      invalidate();
    },
    onError: (e) => { onError(errMsg(e)); invalidate(); },
  });
  const regen = useMutation({
    mutationFn: () => api.regenerateHttpsCert(server.id),
    onSuccess: () => {
      onError('');
      setCertExport(null);
      setNotice('Sertifikat HTTPS dibuat ulang dengan fingerprint baru. Perangkat lain harus memasang ulang sertifikat publiknya.');
      invalidate();
    },
    onError: (e) => onError(errMsg(e)),
  });
  const exportCert = useMutation({
    mutationFn: () => api.exportHttpsCert(server.id),
    onSuccess: (result) => {
      onError('');
      setCertExport(result);
      // Coba unduh sebagai file .crt; bila WebView tidak mendukung
      // unduhan blob, PEM di bawah tetap dapat disalin manual.
      try {
        const blob = new Blob([result.pem], { type: 'application/x-x509-ca-cert' });
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download = result.filename;
        a.click();
        URL.revokeObjectURL(url);
      } catch { /* PEM tetap ditampilkan untuk disalin */ }
    },
    onError: (e) => onError(errMsg(e)),
  });

  return (
    <div className="mt-3 rounded-lg border border-slate-200 dark:border-slate-700 p-3 space-y-3">
      <p className="font-medium text-sm">Document root &amp; HTTPS lokal</p>
      {notice && <div className="rounded-lg bg-success/10 border border-success/40 text-sm px-3 py-2">{notice}</div>}
      <div className="space-y-2">
        <label className="block text-sm">
          <span className="text-xs font-medium text-slate-600 dark:text-slate-400">Document root (relatif terhadap proyek, mis. public; . untuk root proyek)</span>
          <input aria-label="Document root server" className={inputCls} value={docRoot} onChange={(e) => setDocRoot(e.target.value)} placeholder="public" />
        </label>
        <p className="text-xs text-slate-600 dark:text-slate-400">
          Sekarang: <span className="font-mono">{server.document_root}</span>
          {server.pending_document_root && <> · menunggu restart: <span className="font-mono">{server.pending_document_root}</span></>}
          {running
            ? ' Server sedang berjalan: perubahan tersimpan sebagai pending dan baru berlaku setelah Restart; server berjalan tidak berubah diam-diam.'
            : ' Server berhenti: perubahan langsung berlaku pada Start berikutnya.'}
        </p>
        <button type="button" className={btnPrimary} disabled={saveDocRoot.isPending} onClick={() => saveDocRoot.mutate()}>
          {saveDocRoot.isPending ? 'Menyimpan…' : 'Simpan document root'}
        </button>
      </div>
      <div className="space-y-2 border-t border-slate-200 dark:border-slate-700 pt-3">
        <label className="flex items-start gap-2 text-sm">
          <input type="checkbox" className="mt-0.5" checked={httpsEnabled} onChange={(e) => setHttpsEnabled(e.target.checked)} />
          <span><Lock size={14} className="inline" /> Aktifkan HTTPS lokal (proxy TLS di core, sertifikat self-signed)</span>
        </label>
        {httpsEnabled && (
          <label className="block text-sm">
            <span className="text-xs font-medium text-slate-600 dark:text-slate-400">Port HTTPS</span>
            <input aria-label="Port HTTPS" className={inputCls} inputMode="numeric" value={httpsPort} onChange={(e) => setHttpsPort(e.target.value)} />
          </label>
        )}
        {httpsEnabled && !httpsPortValid && (
          <p className="text-xs text-danger">Port HTTPS harus bilangan 1024–65535 dan tidak sama dengan port HTTP ({server.port}).</p>
        )}
        <p className="text-xs text-slate-600 dark:text-slate-400">
          HTTPS bekerja untuk semua engine: core mengakhiri TLS lalu meneruskan ke backend HTTP server ini.
          {server.bind_lan
            ? ' Akses LAN server ini terbuka, jadi HTTPS juga dapat dibuka dari perangkat lain di Wi-Fi yang sama.'
            : ' Akses LAN server ini tertutup, jadi HTTPS hanya dapat dibuka dari perangkat ini (127.0.0.1). Aktifkan "Buka akses LAN" saat membuat server bila ingin dibuka lewat IP LAN.'}
          {running ? ' Perubahan HTTPS diterapkan sekarang juga.' : ' HTTPS menyala saat server di-start.'}
        </p>
        <button type="button" className={btnPrimary} disabled={saveHttps.isPending || (httpsEnabled && !httpsPortValid)} onClick={() => saveHttps.mutate()}>
          {saveHttps.isPending ? 'Menerapkan…' : 'Terapkan HTTPS'}
        </button>
        {server.https_enabled && (
          <div className="text-xs space-y-1">
            <p>Status HTTPS: <span className="font-medium">{server.https_status === 'running' ? 'berjalan' : server.https_status === 'error' ? 'gagal' : 'mati (server berhenti)'}</span>
              {server.https_port ? <> · port {server.https_port}</> : null}</p>
            {server.https_url_local && <p>Lokal: <span className="break-all font-mono">{server.https_url_local}</span></p>}
            <p>LAN: {server.https_url_lan ? <span className="break-all font-mono">{server.https_url_lan}</span> : server.bind_lan ? 'IP LAN tidak terdeteksi' : 'tidak dibuka (bind LAN nonaktif)'}</p>
            {server.https_error && <p className="text-danger break-all">Error HTTPS: {server.https_error}</p>}
            {server.https_cert_fingerprint && (
              <p>Fingerprint sertifikat CA lokal (SHA-256): <span className="break-all font-mono">{server.https_cert_fingerprint}</span></p>
            )}
            {server.https_cert_sans && <p>Nama/IP pada sertifikat (SAN): <span className="break-all font-mono">{server.https_cert_sans}</span></p>}
            <div className="rounded-lg bg-warning/10 border border-warning/40 px-3 py-2" role="alert">
              Sertifikat ini self-signed (CA lokal buatan aplikasi, bukan CA publik). Browser akan menampilkan
              peringatan keamanan sampai sertifikat publiknya dipasang dan dipercaya manual di perangkat yang membuka.
              Kunci privat tidak pernah diekspor.
            </div>
            <div className="flex flex-wrap gap-2">
              <button type="button" className={btnGhost} disabled={exportCert.isPending} onClick={() => exportCert.mutate()}>
                <Download size={14} /> {exportCert.isPending ? 'Mengekspor…' : 'Unduh/ekspor sertifikat publik (.crt)'}
              </button>
              <button type="button" className={btnGhost} disabled={regen.isPending}
                onClick={() => { if (window.confirm('Buat ulang sertifikat HTTPS? Fingerprint berubah dan perangkat lain harus memasang ulang sertifikat publiknya.')) regen.mutate(); }}>
                <RefreshCw size={14} /> {regen.isPending ? 'Membuat ulang…' : 'Buat ulang sertifikat'}
              </button>
            </div>
            <p className="text-slate-600 dark:text-slate-400">
              Buat ulang sertifikat bila IP LAN perangkat berubah (SAN lama tidak lagi cocok).
            </p>
            {certExport && (
              <div className="space-y-1">
                <p>Sertifikat publik diekspor ke <span className="break-all font-mono">{certExport.path}</span> ({certExport.filename}).
                  Bila unduhan tidak muncul di WebView, salin PEM berikut ke file .crt lalu pasang manual di perangkat lain:</p>
                <textarea aria-label="Sertifikat publik PEM" className={`${inputCls} font-mono`} rows={6} readOnly value={certExport.pem} />
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

function PythonPanel({ project }: { project: Project }) {
  const qc = useQueryClient();
  const [output, setOutput] = useState('');
  const [error, setError] = useState('');
  const info = useQuery({ queryKey: ['python-info'], queryFn: api.pythonInfo });
  const proj = useQuery({ queryKey: ['project-python', project.id], queryFn: () => api.projectPython(project.id) });

  const onAction = (r: { ok: boolean; output: string }) => {
    setOutput(r.output);
    setError('');
    void qc.invalidateQueries({ queryKey: ['project-python', project.id] });
  };
  const venv = useMutation({ mutationFn: () => api.createPythonVenv(project.id), onSuccess: onAction, onError: (e) => setError(errMsg(e)) });
  const install = useMutation({ mutationFn: () => api.installPythonDeps(project.id), onSuccess: onAction, onError: (e) => setError(errMsg(e)) });

  return (
    <Card title={`Python: ${project.name}`}>
      <div className="space-y-2">
        {error && <ErrorBox message={error} />}
        {info.isLoading ? <SkeletonRows rows={2} /> : info.isError ? (
          <ErrorBox message={info.error instanceof Error ? info.error.message : 'Gagal memuat info Python.'} />
        ) : !info.data?.available ? (
          <p className="text-sm text-slate-600 dark:text-slate-400">
            Runtime Python belum tersedia{info.data?.error ? `: ${info.data.error}` : ''}. Panel dependensi Python tidak dapat dijalankan sampai runtime tersedia.
          </p>
        ) : (
          <>
            <p className="text-sm">
              Python {info.data.version ?? 'terdeteksi'}
              {info.data.executable ? <span className="text-slate-600 dark:text-slate-400"> · {info.data.executable}</span> : null}
              {' · pip: '}{info.data.pip_available ? 'tersedia' : 'tidak tersedia'}
            </p>
            {proj.isLoading ? <SkeletonRows rows={2} /> : proj.isError ? (
              <ErrorBox message={proj.error instanceof Error ? proj.error.message : 'Gagal memuat status Python proyek.'} />
            ) : proj.data ? (
              <>
                <p className="text-sm">
                  venv: {proj.data.venv_exists ? `sudah dibuat${proj.data.venv_path ? ` di ${proj.data.venv_path}` : ''}` : 'belum dibuat'}
                  {' · requirements.txt: '}{proj.data.requirements_exists ? 'ada' : 'tidak ada'}
                </p>
                {proj.data.entry && (
                  <p className="text-xs text-slate-600 dark:text-slate-400">Entry{proj.data.entry_kind ? ` (${proj.data.entry_kind})` : ''}: <span className="font-mono">{proj.data.entry}</span></p>
                )}
                <div className="flex flex-wrap gap-2">
                  {!proj.data.venv_exists && (
                    <button type="button" className={btnGhost} disabled={venv.isPending} onClick={() => venv.mutate()}>
                      {venv.isPending ? 'Membuat venv…' : 'Buat venv'}
                    </button>
                  )}
                  <button type="button" className={btnGhost} disabled={install.isPending} onClick={() => install.mutate()}>
                    {install.isPending ? 'Menginstal…' : 'Instal dependensi'}
                  </button>
                </div>
                {output && <pre className="text-xs font-mono whitespace-pre-wrap break-all rounded-lg bg-slate-50 dark:bg-darkbg p-2 max-h-48 overflow-auto">{output}</pre>}
                <p className="text-xs font-medium text-slate-600 dark:text-slate-400">Paket terpasang ({proj.data.packages.length})</p>
                {proj.data.packages.length === 0 ? (
                  <p className="text-sm text-slate-600 dark:text-slate-400">Belum ada paket yang dilaporkan Core.</p>
                ) : (
                  <div className="flex flex-wrap gap-1.5">
                    {proj.data.packages.map((p) => (
                      <span key={p.name} className="rounded-full bg-slate-100 dark:bg-darkbg border border-slate-200 dark:border-slate-700 px-2 py-0.5 text-xs font-mono">{p.name} {p.version}</span>
                    ))}
                  </div>
                )}
              </>
            ) : null}
          </>
        )}
      </div>
    </Card>
  );
}

function NodePanel({ project }: { project: Project }) {
  const qc = useQueryClient();
  const [output, setOutput] = useState('');
  const [error, setError] = useState('');
  const proj = useQuery({ queryKey: ['project-node', project.id], queryFn: () => api.projectNode(project.id) });
  const install = useMutation({
    mutationFn: () => api.installNodeDeps(project.id),
    onSuccess: (r) => {
      setOutput(r.output);
      setError('');
      void qc.invalidateQueries({ queryKey: ['project-node', project.id] });
    },
    onError: (e) => setError(errMsg(e)),
  });

  const scriptEntries = Object.entries(proj.data?.scripts ?? {});

  return (
    <Card title={`Node.js: ${project.name}`}>
      <div className="space-y-2">
        {error && <ErrorBox message={error} />}
        {proj.isLoading ? <SkeletonRows rows={2} /> : proj.isError ? (
          <ErrorBox message={proj.error instanceof Error ? proj.error.message : 'Gagal memuat status Node proyek.'} />
        ) : proj.data ? (
          <>
            <p className="text-sm">
              package.json: {proj.data.package_json_exists ? 'ada' : 'tidak ada'}
              {' · node_modules: '}{proj.data.node_modules_exists ? 'sudah terinstal' : 'belum terinstal'}
              {' · npm: '}{proj.data.npm_available ? 'tersedia' : 'tidak tersedia'}
            </p>
            {proj.data.entry && <p className="text-xs text-slate-600 dark:text-slate-400">Entry: <span className="font-mono">{proj.data.entry}</span></p>}
            <p className="text-xs font-medium text-slate-600 dark:text-slate-400">Script terdeteksi ({scriptEntries.length})</p>
            {scriptEntries.length === 0 ? (
              <p className="text-sm text-slate-600 dark:text-slate-400">Tidak ada script di package.json proyek ini.</p>
            ) : (
              <div className="space-y-1">
                {scriptEntries.map(([name, cmd]) => (
                  <p key={name} className="text-xs font-mono break-all"><span className="font-medium">{name}</span>: {cmd}</p>
                ))}
              </div>
            )}
            {proj.data.npm_available ? (
              <button type="button" className={btnGhost} disabled={install.isPending} onClick={() => install.mutate()}>
                {install.isPending ? 'Menjalankan npm install…' : 'npm install'}
              </button>
            ) : (
              <p className="text-sm text-slate-600 dark:text-slate-400">npm belum tersedia di perangkat ini, jadi instalasi dependensi tidak dapat dijalankan.</p>
            )}
            {output && <pre className="text-xs font-mono whitespace-pre-wrap break-all rounded-lg bg-slate-50 dark:bg-darkbg p-2 max-h-48 overflow-auto">{output}</pre>}
          </>
        ) : null}
      </div>
    </Card>
  );
}

function BatteryRestrictionBanner({ servers }: { servers: ServerInstance[] }) {
  const [error, setError] = useState('');
  const power = useQuery({
    queryKey: ['power-status'],
    queryFn: getPowerStatus,
    enabled: isNativeWebForge(),
    refetchInterval: 10000,
  });
  const hasActiveServer = servers.some((s) => ['starting', 'running', 'degraded'].includes(s.status));
  if (!isNativeWebForge() || !hasActiveServer || !power.data || power.data.ignoringBatteryOptimizations) {
    return null;
  }
  return (
    <div className="rounded-lg bg-warning/10 border border-warning/40 text-sm px-3 py-2 space-y-2" role="alert">
      <p>
        <strong>Baterai aplikasi masih dibatasi Android.</strong> Selama server berjalan, pembatasan baterai dan
        freezer HyperOS dapat membuat proses server tidak mendapat CPU saat aplikasi di background atau layar mati,
        sehingga request bisa menggantung. Aplikasi tidak dapat memaksa pengecualian ini dari dalam.
      </p>
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          className={btnPrimary}
          onClick={() => {
            setError('');
            requestIgnoreBatteryOptimizations()
              .then(() => power.refetch())
              .catch((e) => setError(errMsg(e)));
          }}
        >
          Minta pengecualian baterai
        </button>
        <button
          type="button"
          className={btnGhost}
          onClick={() => {
            setError('');
            openBatterySettings().catch((e) => setError(errMsg(e)));
          }}
        >
          Buka pengaturan baterai
        </button>
      </div>
      <p className="text-xs">
        Panduan manual HyperOS: buka Pengaturan → Aplikasi → WebForge Mobile → Autostart, lalu aktifkan Autostart.
        Status Autostart tidak dapat dideteksi atau diubah lewat API Android, jadi langkah ini harus dilakukan manual.
      </p>
      {error && <ErrorBox message={error} />}
    </div>
  );
}

export function Servers() {
  const qc = useQueryClient();
  const [projectId, setProjectId] = useState('');
  const [engine, setEngine] = useState<ServerEngine>('static');
  const [port, setPort] = useState('8080');
  const [bindLan, setBindLan] = useState(false);
  const [httpsEnabled, setHttpsEnabled] = useState(false);
  const [httpsPort, setHttpsPort] = useState('');
  const [docRoot, setDocRoot] = useState('');
  const [proxyPort, setProxyPort] = useState('');
  const [command, setCommand] = useState('');
  const [phpVersionOverride, setPhpVersionOverride] = useState<string | null>(null);
  const [formError, setFormError] = useState('');
  const [logsFor, setLogsFor] = useState<string | null>(null);
  const [configFor, setConfigFor] = useState<string | null>(null);
  const [settingsFor, setSettingsFor] = useState<string | null>(null);
  const [lanResults, setLanResults] = useState<Record<string, LanTestResult>>({});

  const servers = useQuery({ queryKey: ['servers'], queryFn: api.servers, refetchInterval: 3000 });
  const projects = useQuery({ queryKey: ['projects'], queryFn: api.projects });
  const runtimes = useQuery({ queryKey: ['runtimes'], queryFn: () => api.runtimes() });
  const phpInfo = useQuery({ queryKey: ['php-info'], queryFn: () => api.phpInfo() });
  const logs = useQuery({
    queryKey: ['server-logs', logsFor],
    queryFn: () => api.serverLogs(logsFor as string),
    enabled: logsFor !== null,
    refetchInterval: 3000,
  });

  const invalidate = () => { void qc.invalidateQueries({ queryKey: ['servers'] }); };
  const onErr = (e: unknown) => setFormError(errMsg(e));

  const selectedProject = (projects.data ?? []).find((p) => p.id === projectId) ?? null;
  const selectedIsPhp = isPhpProject(selectedProject);
  const selectedIsPython = isPythonProject(selectedProject);
  const selectedIsNode = isNodeProject(selectedProject);
  const runtimeList = runtimes.data ?? [];
  const engineOptions = availableEngines(selectedProject, runtimeList);
  const unavailableEngines = relevantEngines(selectedProject)
    .filter((e) => e !== 'static' && !engineOptions.includes(e))
    .map((e) => ({ engine: e, reason: runtimeList.find((r) => r.id === e)?.reason ?? null }));

  useEffect(() => {
    if (!engineOptions.includes(engine)) setEngine(engineOptions[0] ?? 'static');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [engineOptions.join(','), engine]);

  function onProjectChange(id: string) {
    setProjectId(id);
    setPhpVersionOverride(null);
    const p = (projects.data ?? []).find((x) => x.id === id) ?? null;
    const options = availableEngines(p, runtimeList);
    if (isPhpProject(p) && options.includes('php')) setEngine('php');
    else if (isPythonProject(p) && options.includes('python')) setEngine('python');
    else if (isNodeProject(p) && options.includes('node')) setEngine('node');
    else setEngine('static');
    setDocRoot(isPhpProject(p) ? p?.framework?.recommended_document_root ?? '' : '');
  }

  const portNum = Number(port);
  const portValid = Number.isInteger(portNum) && portNum >= 1024 && portNum <= 65535;
  const proxyNum = Number(proxyPort);
  const proxyValid = proxyPort.trim() === '' || (Number.isInteger(proxyNum) && proxyNum >= 1024 && proxyNum <= 65535);
  const isWebServerEngine = WEB_SERVER_ENGINES.includes(engine);
  const isCommandEngine = engine === 'python' || engine === 'node';
  const needsPhpVersion = selectedIsPhp && (engine === 'php' || isWebServerEngine);
  const phpVersions = phpVersionOptions(phpInfo.data);
  const defaultPhpVersion = resolveDefaultPhpVersion(selectedProject, phpInfo.data);
  const phpVersion = phpVersionOverride ?? defaultPhpVersion;
  const selectedPhpVersionInfo = phpVersions.find((v) => v.version === phpVersion) ?? null;
  const phpVersionUnavailable = needsPhpVersion && !phpInfo.isLoading && (!selectedPhpVersionInfo || !selectedPhpVersionInfo.available);

  const create = useMutation({
    mutationFn: () => {
      const body: CreateServerBody = {
        project_id: projectId, engine, port: portNum, bind_lan: bindLan,
        document_root: docRoot.trim() || undefined,
      };
      if (isWebServerEngine && proxyPort.trim()) body.proxy_port = proxyNum;
      if (isCommandEngine && command.trim()) body.command = command.trim();
      if (needsPhpVersion && phpVersion) body.php_version = phpVersion;
      if (httpsEnabled) {
        body.https_enabled = true;
        const hp = Number(httpsPort);
        if (httpsPort.trim() && Number.isInteger(hp)) body.https_port = hp;
      }
      return api.createServer(body);
    },
    onSuccess: () => { setFormError(''); invalidate(); },
    onError: onErr,
  });
  const act = useMutation({
    mutationFn: ({ id, action }: { id: string; action: 'start' | 'stop' | 'restart' | 'reload' }) =>
      action === 'start' ? api.startServer(id)
        : action === 'stop' ? api.stopServer(id)
          : action === 'restart' ? api.restartServer(id)
            : api.reloadServer(id),
    onSuccess: () => { setFormError(''); invalidate(); },
    onError: onErr,
  });
  const remove = useMutation({
    mutationFn: (id: string) => api.deleteServer(id),
    onSuccess: () => { setFormError(''); invalidate(); },
    onError: onErr,
  });
  const testLan = useMutation({
    mutationFn: (id: string) => api.testLan(id),
    onSuccess: (result, id) => {
      setLanResults((prev) => ({ ...prev, [id]: result }));
      setFormError('');
    },
    onError: onErr,
  });

  const apachePhp = selectedIsPhp && engine === 'apache';
  const phpComposite = selectedIsPhp && (engine === 'nginx' || engine === 'caddy') && proxyPort.trim() === '';
  const createDisabledReason = create.isPending
    ? 'Sedang membuat server…'
    : !projectId
      ? 'Pilih proyek terlebih dahulu.'
      : !portValid
        ? 'Port tidak valid: isi bilangan 1024–65535.'
        : !proxyValid
          ? 'Port backend reverse proxy tidak valid: isi bilangan 1024–65535 atau kosongkan.'
          : needsPhpVersion && phpInfo.isLoading
            ? 'Memuat daftar versi PHP dari Core…'
            : phpVersionUnavailable
              ? `Versi PHP ${phpVersion || 'yang dipilih'} tidak tersedia di perangkat ini${selectedPhpVersionInfo?.error ? `: ${selectedPhpVersionInfo.error}` : ''}. Pilih versi PHP lain yang tersedia.`
              : '';

  return (
    <div className="space-y-4">
      {formError && <ErrorBox message={formError} />}
      <BatteryRestrictionBanner servers={servers.data ?? []} />

      <Card title="Buat server">
        <div className="space-y-2">
          <select className={inputCls} value={projectId} onChange={(e) => onProjectChange(e.target.value)}>
            <option value="">— Pilih proyek —</option>
            {(projects.data ?? []).map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
          <label className="block text-sm">
            <span className="text-xs font-medium text-slate-600 dark:text-slate-400">Engine</span>
            <select className={inputCls} value={engine} onChange={(e) => setEngine(e.target.value as ServerEngine)}>
              {engineOptions.map((e) => <option key={e} value={e}>{ENGINE_LABELS[e]}</option>)}
            </select>
          </label>
          {!selectedProject && <p className="text-xs text-slate-600 dark:text-slate-400">Pilih proyek untuk melihat engine yang sesuai dengan proyek itu.</p>}
          {runtimes.isLoading && <p className="text-xs text-slate-600 dark:text-slate-400">Memuat daftar runtime… engine selain Static muncul setelah runtime termuat.</p>}
          {selectedProject && unavailableEngines.length > 0 && (
            <p className="text-xs text-slate-600 dark:text-slate-400">
              Engine berikut tidak ditampilkan karena runtime-nya belum tersedia:{' '}
              {unavailableEngines.map((u) => `${ENGINE_LABELS[u.engine]}${u.reason ? ` (${u.reason})` : ''}`).join('; ')}.
            </p>
          )}
          {needsPhpVersion && (
            <label className="block text-sm">
              <span className="text-xs font-medium text-slate-700 dark:text-slate-300">Versi PHP</span>
              <select className={inputCls} value={phpVersion} disabled={phpInfo.isLoading || phpVersions.length === 0}
                onChange={(e) => setPhpVersionOverride(e.target.value)}>
                {phpVersions.length === 0 && <option value="">Versi PHP belum tersedia</option>}
                {phpVersions.map((v) => (
                  <option key={v.version} value={v.version} disabled={!v.available}>
                    PHP {v.version}{v.patch_version ? ` (${v.patch_version})` : ''}{v.available ? '' : ' — tidak tersedia'}
                  </option>
                ))}
              </select>
              <span className="block text-xs text-slate-700 dark:text-slate-300 mt-1">
                {phpInfo.isLoading
                  ? 'Memuat daftar versi PHP dari Core…'
                  : phpInfo.isError
                    ? `Daftar versi PHP gagal dimuat: ${phpInfo.error instanceof Error ? phpInfo.error.message : 'error tidak diketahui'}`
                    : selectedPhpVersionInfo
                      ? selectedPhpVersionInfo.available
                        ? `PHP ${selectedPhpVersionInfo.version} tersedia${selectedPhpVersionInfo.fpm_available ? ' dengan PHP-FPM' : ''}.`
                        : `PHP ${selectedPhpVersionInfo.version} tidak tersedia${selectedPhpVersionInfo.error ? `: ${selectedPhpVersionInfo.error}` : ''}.`
                      : 'Tidak ada versi PHP yang dilaporkan Core.'}
              </span>
            </label>
          )}
          <input className={inputCls} inputMode="numeric" placeholder="Port (1024–65535)" value={port} onChange={(e) => setPort(e.target.value)} />
          {!portValid && port !== '' && <p className="text-xs text-danger">Port harus bilangan 1024–65535.</p>}
          {phpComposite && (
            <div className="rounded-lg bg-success/10 border border-success/40 text-sm px-3 py-2">
              Mode komposit PHP: {ENGINE_LABELS[engine]} akan meneruskan request PHP ke backend PHP-FPM internal
              yang dinyalakan otomatis, sehingga index.php dieksekusi nyata.
            </div>
          )}
          {apachePhp && (
            <div className="rounded-lg bg-success/10 border border-success/40 text-sm px-3 py-2">
              Apache menjalankan PHP via PHP-FPM: request PHP diteruskan ke PHP-FPM versi terpilih, sehingga index.php dieksekusi nyata.
            </div>
          )}
          {selectedIsPhp && engine === 'static' && (
            <div className="rounded-lg bg-warning/10 border border-warning/40 text-sm px-3 py-2" role="alert">
              Engine Static tidak mengeksekusi PHP. Proyek PHP tanpa index.html dapat menghasilkan 403/404 pada /.
              Gunakan engine PHP, Nginx, atau Caddy agar index.php berjalan.
            </div>
          )}
          {(engine === 'caddy' || engine === 'nginx') && (
            <>
              <label className="block text-sm">
                <span className="text-xs font-medium text-slate-600 dark:text-slate-400">Port backend reverse proxy (opsional)</span>
                <input className={inputCls} inputMode="numeric" placeholder="mis. 3000" value={proxyPort} onChange={(e) => setProxyPort(e.target.value)} />
              </label>
              {!proxyValid && <p className="text-xs text-danger">Port backend harus bilangan 1024–65535 atau dikosongkan.</p>}
            </>
          )}
          {engine === 'apache' && (
            <p className="text-xs text-slate-700 dark:text-slate-300">Untuk PHP, Apache memakai mod_proxy_fcgi ke PHP-FPM. Reverse proxy umum ke backend lain tetap tidak tersedia di Apache; gunakan Caddy atau Nginx untuk itu.</p>
          )}
          {isCommandEngine && (
            <label className="block text-sm">
              <span className="text-xs font-medium text-slate-600 dark:text-slate-400">Perintah menjalankan (opsional)</span>
              <input className={inputCls} placeholder={engine === 'python' ? 'mis. python app.py' : 'mis. npm start'} value={command} onChange={(e) => setCommand(e.target.value)} />
            </label>
          )}
          <input className={inputCls} placeholder="Document root relatif (opsional, mis. public)" value={docRoot} onChange={(e) => setDocRoot(e.target.value)} />
          {selectedIsPhp && selectedProject?.framework && (
            <p className="text-xs text-slate-600 dark:text-slate-400">Rekomendasi deteksi {selectedProject.framework.framework}: document root <span className="font-mono">{selectedProject.framework.recommended_document_root}</span>.</p>
          )}
          <label className="flex items-start gap-2 text-sm">
            <input type="checkbox" className="mt-0.5" checked={bindLan} onChange={(e) => setBindLan(e.target.checked)} />
            <span>Buka akses LAN (bind 0.0.0.0)</span>
          </label>
          {bindLan && (
            <div className="rounded-lg bg-warning/10 border border-warning/40 text-sm px-3 py-2" role="alert">
              <strong>Peringatan eksposur:</strong> server dapat diakses semua perangkat di jaringan Wi-Fi yang sama.
              Aktifkan hanya di jaringan tepercaya, dan matikan bila tidak diperlukan.
            </div>
          )}
          <label className="flex items-start gap-2 text-sm">
            <input type="checkbox" className="mt-0.5" checked={httpsEnabled} onChange={(e) => setHttpsEnabled(e.target.checked)} />
            <span>Aktifkan HTTPS lokal (sertifikat self-signed, proxy TLS di core)</span>
          </label>
          {httpsEnabled && (
            <>
              <label className="block text-sm">
                <span className="text-xs font-medium text-slate-600 dark:text-slate-400">Port HTTPS (kosong = port HTTP + 443)</span>
                <input aria-label="Port HTTPS server baru" className={inputCls} inputMode="numeric" placeholder="mis. 8443" value={httpsPort} onChange={(e) => setHttpsPort(e.target.value)} />
              </label>
              <p className="text-xs text-slate-600 dark:text-slate-400">
                Browser menampilkan peringatan sertifikat self-signed sampai sertifikat publiknya dipasang/dipercaya manual.
                {bindLan ? ' HTTPS dapat dibuka lewat IP LAN.' : ' Tanpa akses LAN, HTTPS hanya dari perangkat ini (127.0.0.1).'}
              </p>
            </>
          )}
          <button type="button" className={btnPrimary} disabled={!!createDisabledReason} onClick={() => create.mutate()}>
            {create.isPending ? 'Membuat…' : 'Buat server'}
          </button>
          {createDisabledReason && (
            <p className="text-xs text-slate-800 dark:text-slate-200" role="status">Tombol nonaktif: {createDisabledReason}</p>
          )}
          <p className="text-xs text-slate-600 dark:text-slate-400">Engine yang tampil hanya yang runtime-nya tersedia dan sesuai proyek terpilih. Bila Core menolak pembuatan server, pesan errornya ditampilkan apa adanya di atas.</p>
        </div>
      </Card>

      {selectedProject && selectedIsPython && <PythonPanel project={selectedProject} />}
      {selectedProject && selectedIsNode && <NodePanel project={selectedProject} />}

      <Card title="Server">
        {servers.isLoading ? <SkeletonRows rows={3} /> : servers.isError ? <ErrorBox message="Gagal memuat server." /> : (servers.data?.length ?? 0) === 0 ? (
          <EmptyBox message="Belum ada server. Buat server dari proyek di atas." />
        ) : (
          <div className="space-y-3">
            {servers.data!.map((s) => {
              const isWebServer = WEB_SERVER_ENGINES.includes(s.engine as ServerEngine);
              return (
                <div key={s.id} className="wf-glass-panel rounded-lg p-3">
                  <div className="flex items-center justify-between gap-2">
                    <p className="font-medium text-sm">{s.project_name} <span className="text-slate-600 dark:text-slate-400">· {s.engine} · :{s.port}</span></p>
                    <StatusPill status={s.status} />
                  </div>
                  <p className="text-xs text-slate-600 dark:text-slate-400 mt-1">Lokal: <span className="break-all">{s.url_local}</span></p>
                  <p className="text-xs text-slate-600 dark:text-slate-400">LAN: {s.url_lan ?? (s.bind_lan ? 'IP LAN tidak terdeteksi' : 'tidak dibuka')}</p>
                  <p className="text-xs text-slate-600 dark:text-slate-400">
                    Document root: <span className="font-mono">{s.document_root}</span>
                    {s.pending_document_root && <> · pending setelah restart: <span className="font-mono">{s.pending_document_root}</span></>}
                  </p>
                  {s.https_enabled && (
                    <p className="text-xs text-slate-700 dark:text-slate-300">
                      HTTPS: {s.https_status === 'running' ? 'berjalan' : s.https_status === 'error' ? 'gagal' : 'mati'}
                      {s.https_url_lan ? <> · <span className="break-all font-mono">{s.https_url_lan}</span></> : s.https_url_local ? <> · <span className="break-all font-mono">{s.https_url_local}</span></> : null}
                      {' '}(self-signed)
                    </p>
                  )}
                  {s.https_error && <p className="text-xs text-danger break-all">Error HTTPS: {s.https_error}</p>}
                  {s.php_version && <p className="text-xs text-slate-700 dark:text-slate-300">Versi PHP: {s.php_version}</p>}
                  {s.backend_kind && (
                    <p className="text-xs text-slate-700 dark:text-slate-300">
                      Backend: {s.backend_kind === 'php-fpm' ? 'PHP-FPM' : 'Reverse proxy'}
                    </p>
                  )}
                  {s.proxy_port !== null && s.proxy_port !== undefined && <p className="text-xs text-slate-600 dark:text-slate-400">Reverse proxy ke port backend: {s.proxy_port}</p>}
                  {s.backend_port !== null && s.backend_port !== undefined && (
                    <p className="text-xs text-slate-600 dark:text-slate-400">Backend PHP komposit internal: <span className="font-mono">127.0.0.1:{s.backend_port}</span></p>
                  )}
                  {s.command && <p className="text-xs text-slate-600 dark:text-slate-400">Perintah: <span className="font-mono break-all">{s.command}</span></p>}
                  <p className="text-xs text-slate-600 dark:text-slate-400">
                    {(s.status === 'running' || s.status === 'degraded') ? `Uptime ${formatUptime(s.uptime_seconds)} · mulai ${formatDateTime(s.started_at)}` : 'Tidak berjalan'}
                    {s.pid !== null ? ` · PID ${s.pid}` : ''}{s.in_process ? ' · in-process' : ''}
                  </p>
                  {s.warning_message && (
                    <div className="rounded-lg bg-warning/10 border border-warning/40 text-xs px-3 py-2 mt-1" role="alert">
                      {s.warning_message}
                    </div>
                  )}
                  {(s.last_health_at || s.last_health_target || s.last_health_error) && (
                    <p className="text-xs text-slate-600 dark:text-slate-400 mt-1 break-all">
                      Kesehatan terakhir: {s.last_health_target ?? '-'}
                      {s.last_health_status !== null && s.last_health_status !== undefined ? ` · HTTP ${s.last_health_status}` : ''}
                      {s.last_health_at ? ` · ${formatDateTime(s.last_health_at)}` : ''}
                      {(s.health_failures ?? 0) > 0 ? ` · gagal beruntun ${s.health_failures}` : ''}
                      {(s.auto_restart_count ?? 0) > 0 ? ` · restart otomatis ${s.auto_restart_count}` : ''}
                      {s.last_health_error ? ` · ${s.last_health_error}` : ''}
                    </p>
                  )}
                  {s.error_message && <p className="text-xs text-danger mt-1">{s.error_message}</p>}
                  {lanResults[s.id] && (
                    <div className={`rounded-lg border px-3 py-2 mt-1 text-xs ${lanResults[s.id].ok ? 'bg-success/10 border-success/40' : 'bg-danger/10 border-danger/40'}`}>
                      <p className="font-medium">Tes Akses LAN: {lanResults[s.id].ok ? 'berhasil' : 'gagal'}</p>
                      <p className="break-all">
                        {lanResults[s.id].url ?? lanResults[s.id].target ?? '-'}
                        {lanResults[s.id].status_code !== null ? ` · HTTP ${lanResults[s.id].status_code}` : ''}
                        {` · ${lanResults[s.id].duration_ms} ms`}
                      </p>
                      {lanResults[s.id].error && <p className="text-danger break-all">{lanResults[s.id].error}</p>}
                      {lanResults[s.id].warning && <p>{lanResults[s.id].warning}</p>}
                    </div>
                  )}
                  <div className="flex flex-wrap gap-2 mt-2">
                    {(s.status === 'stopped' || s.status === 'error') && (
                      <button type="button" className={btnPrimary} disabled={act.isPending} onClick={() => act.mutate({ id: s.id, action: 'start' })}>
                        <Play size={14} /> Start
                      </button>
                    )}
                    {(s.status === 'running' || s.status === 'degraded') && (
                      <>
                        <button type="button" className={btnGhost} disabled={act.isPending} onClick={() => act.mutate({ id: s.id, action: 'stop' })}>
                          <Square size={14} /> Stop
                        </button>
                        <button type="button" className={btnGhost} disabled={act.isPending} onClick={() => act.mutate({ id: s.id, action: 'restart' })}>
                          <RotateCw size={14} /> Restart
                        </button>
                        {isWebServer && (
                          <button type="button" className={btnGhost} disabled={act.isPending} onClick={() => act.mutate({ id: s.id, action: 'reload' })}>
                            <RefreshCw size={14} /> Reload
                          </button>
                        )}
                        <button type="button" className={btnGhost} disabled={testLan.isPending} onClick={() => testLan.mutate(s.id)}>
                          <Wifi size={14} /> {testLan.isPending ? 'Menguji LAN…' : 'Tes Akses LAN'}
                        </button>
                      </>
                    )}
                    <button type="button" className={btnGhost} onClick={() => setSettingsFor(settingsFor === s.id ? null : s.id)}>
                      {settingsFor === s.id ? 'Tutup docroot & HTTPS' : 'Docroot & HTTPS'}
                    </button>
                    {isWebServer && (
                      <button type="button" className={btnGhost} onClick={() => setConfigFor(configFor === s.id ? null : s.id)}>
                        {configFor === s.id ? 'Tutup konfigurasi' : 'Konfigurasi'}
                      </button>
                    )}
                    <button type="button" className={btnGhost} onClick={() => setLogsFor(logsFor === s.id ? null : s.id)}>
                      {logsFor === s.id ? 'Tutup log' : 'Log'}
                    </button>
                    <button type="button" className={btnGhost} disabled={['running', 'degraded', 'starting', 'stopping'].includes(s.status) || remove.isPending}
                      title={['running', 'degraded', 'starting', 'stopping'].includes(s.status) ? 'Stop server dulu sebelum menghapus' : 'Hapus server'}
                      onClick={() => { if (window.confirm('Hapus server ini?')) remove.mutate(s.id); }}>
                      <Trash2 size={14} /> Hapus
                    </button>
                  </div>
                  {settingsFor === s.id && <ServerSettingsPanel server={s} onError={setFormError} />}
                  {configFor === s.id && isWebServer && <ServerConfigPanel server={s} onError={setFormError} />}
                  {logsFor === s.id && (
                    <div className="mt-2 rounded-lg bg-slate-50 dark:bg-darkbg p-2 max-h-48 overflow-auto">
                      {logs.isLoading ? <SkeletonRows rows={2} /> : logs.isError ? <ErrorBox message="Gagal memuat log server." /> : (logs.data?.length ?? 0) === 0 ? (
                        <EmptyBox message="Belum ada log untuk server ini." />
                      ) : logs.data!.map((l) => (
                        <p key={l.id} className="text-xs font-mono"><span className="text-slate-600 dark:text-slate-400">{formatDateTime(l.created_at)}</span> [{l.level}] {l.message}</p>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </Card>

      <Card title="Runtime">
        {runtimes.isLoading ? <SkeletonRows rows={3} /> : runtimes.isError ? <ErrorBox message="Gagal memuat runtime." /> : (
          <RuntimePanel
            runtimes={runtimeList}
            renderAction={(r) => {
              const engineId = r.id as ServerEngine;
              return r.available && engineOptions.includes(engineId) ? (
                <button type="button" className={btnGhost} onClick={() => setEngine(engineId)}>
                  Pakai engine ini
                </button>
              ) : null;
            }}
          />
        )}
        <p className="text-xs text-slate-600 dark:text-slate-400 mt-2">Runtime yang belum tersedia tidak dapat dijalankan dan tidak ditampilkan tombol start. Tombol "Pakai engine ini" hanya muncul untuk runtime tersedia yang relevan dengan proyek terpilih. "Tes Runtime" menjalankan probe segar dan menampilkan keluaran aslinya.</p>
      </Card>

      <PhpManager />
    </div>
  );
}
