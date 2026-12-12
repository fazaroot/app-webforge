import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { Servers } from '../pages/Servers';
import { api, isNativeWebForge } from '../lib/api';
import type { Project, RuntimeInfo, ServerInstance } from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    health: vi.fn(),
    systemInfo: vi.fn(),
    monitoringCurrent: vi.fn(),
    network: vi.fn(),
    servers: vi.fn(async () => []),
    projects: vi.fn(async () => []),
    project: vi.fn(),
    createProject: vi.fn(),
    registerProject: vi.fn(),
    scanProject: vi.fn(),
    deleteProject: vi.fn(),
    runtimes: vi.fn(async () => []),
    serverLogs: vi.fn(async () => []),
    createServer: vi.fn(),
    startServer: vi.fn(),
    stopServer: vi.fn(),
    restartServer: vi.fn(),
    reloadServer: vi.fn(),
    deleteServer: vi.fn(),
    testLan: vi.fn(),
    serverConfig: vi.fn(),
    putServerConfig: vi.fn(),
    validateServerConfig: vi.fn(),
    putDocumentRoot: vi.fn(),
    putHttps: vi.fn(),
    regenerateHttpsCert: vi.fn(),
    exportHttpsCert: vi.fn(),
    pythonInfo: vi.fn(),
    projectPython: vi.fn(),
    createPythonVenv: vi.fn(),
    installPythonDeps: vi.fn(),
    projectNode: vi.fn(),
    installNodeDeps: vi.fn(),
    phpInfo: vi.fn(),
    phpSettings: vi.fn(),
    putPhpSettings: vi.fn(),
    phpCli: vi.fn(),
    putProjectPhpVersion: vi.fn(),
    projectComposer: vi.fn(),
    runComposer: vi.fn(),
    settings: vi.fn(async () => ({})),
    putSettings: vi.fn(),
    mailSettings: vi.fn(),
    putMailSettings: vi.fn(),
    testMail: vi.fn(),
    securityStatus: vi.fn(),
    sftpStatus: vi.fn(),
    putSftpSettings: vi.fn(),
    startSftp: vi.fn(),
    stopSftp: vi.fn(),
    resetSftpPassword: vi.fn(),
  },
  isNativeWebForge: vi.fn(() => false),
  pickDirectory: vi.fn(),
  getPowerStatus: vi.fn(),
  openBatterySettings: vi.fn(async () => undefined),
  requestIgnoreBatteryOptimizations: vi.fn(async () => ({ ignoringBatteryOptimizations: true })),
  setKeepCpuAwake: vi.fn(),
  resetApiConfigCache: vi.fn(),
  resolveApiConfig: vi.fn(async () => ({ base: 'http://127.0.0.1:8765', token: 'token-uji-panjang' })),
  startCore: vi.fn(async () => undefined),
  getCoreStatus: vi.fn(async () => ({ startupState: 'ready', assetState: 'ready', loadError: null })),
}));

const mockApi = vi.mocked(api);
const mockIsNative = vi.mocked(isNativeWebForge);

function renderWithQuery(ui: React.ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>);
}

const hubProject: Project = {
  id: 'p-hub',
  name: 'pr-social',
  slug: 'pr-social',
  path: '/data/ws/pr-social',
  document_root: 'public',
  created_at: '2026-12-12T00:00:00Z',
  updated_at: '2026-12-12T00:00:00Z',
  php_version: null,
  framework: {
    framework: 'Native PHP',
    language: 'PHP',
    version: null,
    recommended_runtime: 'php',
    recommended_document_root: 'public',
    readiness: 'ready',
    notes: [],
    detected_files: ['public/index.php'],
    php_version_constraint: null,
    recommended_php_version: null,
  },
};

const runtimes: RuntimeInfo[] = [
  { id: 'static', name: 'WebForge Static Server', available: true, version: '0.6.0', reason: null },
  { id: 'php', name: 'PHP', available: true, version: '8.3.14', reason: null },
  { id: 'nginx', name: 'Nginx', available: true, version: '1.26.2', reason: null },
];

const runningServer: ServerInstance = {
  id: 'srv-hub', project_id: 'p-hub', project_name: 'pr-social', engine: 'nginx', port: 8080,
  bind_lan: true, document_root: '.', status: 'running', pid: 42,
  started_at: '2026-12-12T00:00:00Z', uptime_seconds: 60,
  url_local: 'http://127.0.0.1:8080', url_lan: 'http://192.168.1.20:8080',
  error_message: null, config_text: null, proxy_port: null, command: null,
  backend_kind: 'php-fpm', backend_port: 19001,
  pending_document_root: null,
  https_enabled: true, https_port: 8443, https_status: 'running', https_error: null,
  https_url_local: 'https://127.0.0.1:8443', https_url_lan: 'https://192.168.1.20:8443',
  https_cert_fingerprint: 'AA:BB:CC:DD',
  https_cert_sans: 'localhost, 127.0.0.1, ::1, 192.168.1.20',
  https_cert_created_at: '2026-12-12T00:00:00Z',
};

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  vi.stubGlobal('matchMedia', vi.fn().mockImplementation((query: string) => ({
    matches: false,
    media: query,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  })));
  mockIsNative.mockReturnValue(false);
  mockApi.projects.mockResolvedValue([hubProject]);
  mockApi.servers.mockResolvedValue([runningServer]);
  mockApi.runtimes.mockResolvedValue(runtimes);
  mockApi.phpInfo.mockResolvedValue({
    available: true, version: '8.3.14', extensions: [], binary_path: '/data/php83',
    error: null, selected_version: '8.3',
    versions: [
      { version: '8.3', patch_version: '8.3.14', available: true, fpm_available: true, extensions: [], binary_path: '/data/php83', fpm_binary_path: '/data/php-fpm83', error: null },
    ],
    composer: { available: true, version: '2.8.0', path: '/data/composer', error: null },
  });
  mockApi.phpSettings.mockResolvedValue({
    memory_limit: '256M', upload_max_filesize: '32M', post_max_size: '32M',
    max_execution_time: 60, date_timezone: 'Asia/Jakarta', display_errors: true,
  });
});

describe('Servers v0.6.0 HTTPS lokal + edit docroot', () => {
  it('kartu server menampilkan docroot dan URL HTTPS self-signed', async () => {
    renderWithQuery(<Servers />);
    expect(await screen.findByText(/Document root:/)).toBeInTheDocument();
    expect(screen.getByText(/HTTPS: berjalan/)).toBeInTheDocument();
    expect(screen.getByText(/https:\/\/192\.168\.1\.20:8443/)).toBeInTheDocument();
    expect(screen.getByText(/\(self-signed\)/)).toBeInTheDocument();
  });

  it('panel Docroot & HTTPS: fingerprint, SAN, peringatan self-signed, ekspor sertifikat', async () => {
    mockApi.exportHttpsCert.mockResolvedValue({
      filename: 'webforge-https-pr-social-srv-hub.crt',
      path: '/data/ws/exports/webforge-https-pr-social-srv-hub.crt',
      pem: '-----BEGIN CERTIFICATE-----\nZm9v\n-----END CERTIFICATE-----\n',
      fingerprint: 'AA:BB:CC:DD',
      sans: ['localhost', '127.0.0.1'],
    });
    renderWithQuery(<Servers />);
    fireEvent.click(await screen.findByRole('button', { name: 'Docroot & HTTPS' }));
    expect(await screen.findByText(/Fingerprint sertifikat CA lokal/)).toBeInTheDocument();
    expect(screen.getByText(/AA:BB:CC:DD/)).toBeInTheDocument();
    expect(screen.getByText(/localhost, 127\.0\.0\.1, ::1, 192\.168\.1\.20/)).toBeInTheDocument();
    expect(screen.getByText(/Sertifikat ini self-signed/)).toBeInTheDocument();
    expect(screen.getByText(/Kunci privat tidak pernah diekspor/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Unduh\/ekspor sertifikat publik/ }));
    await waitFor(() => expect(mockApi.exportHttpsCert).toHaveBeenCalledWith('srv-hub'));
    expect(await screen.findByLabelText('Sertifikat publik PEM')).toBeInTheDocument();
  });

  it('edit docroot server berjalan tersimpan pending dan dinyatakan berlaku setelah restart', async () => {
    mockApi.putDocumentRoot.mockResolvedValue({ ...runningServer, pending_document_root: 'public' });
    renderWithQuery(<Servers />);
    fireEvent.click(await screen.findByRole('button', { name: 'Docroot & HTTPS' }));
    const input = await screen.findByLabelText('Document root server');
    expect(screen.getByText(/baru berlaku setelah Restart/)).toBeInTheDocument();
    fireEvent.change(input, { target: { value: 'public' } });
    fireEvent.click(screen.getByRole('button', { name: 'Simpan document root' }));
    await waitFor(() => expect(mockApi.putDocumentRoot).toHaveBeenCalledWith('srv-hub', 'public'));
    expect(await screen.findByText(/berlaku setelah server di-restart/)).toBeInTheDocument();
  });

  it('toggle HTTPS menerapkan port yang diisi', async () => {
    mockApi.servers.mockResolvedValue([{ ...runningServer, https_enabled: false, https_port: null, https_status: 'off', https_url_local: null, https_url_lan: null, https_cert_fingerprint: null, https_cert_sans: null }]);
    mockApi.putHttps.mockResolvedValue(runningServer);
    renderWithQuery(<Servers />);
    fireEvent.click(await screen.findByRole('button', { name: 'Docroot & HTTPS' }));
    fireEvent.click(await screen.findByLabelText(/Aktifkan HTTPS lokal \(proxy TLS di core/));
    const portInput = await screen.findByLabelText('Port HTTPS');
    fireEvent.change(portInput, { target: { value: '8443' } });
    fireEvent.click(screen.getByRole('button', { name: 'Terapkan HTTPS' }));
    await waitFor(() => expect(mockApi.putHttps).toHaveBeenCalledWith('srv-hub', true, 8443));
    expect(await screen.findByText(/HTTPS lokal aktif sekarang di port 8443/)).toBeInTheDocument();
  });
});
