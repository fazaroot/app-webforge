//! HTTPS lokal per server (v0.6.0).
//!
//! Arsitektur seragam untuk semua engine TANPA mod_ssl dan tanpa TLS di
//! engine mana pun: core Rust mengakhiri TLS (rustls + ring) pada port
//! HTTPS server, lalu meneruskan aliran TCP hasil dekripsi apa adanya
//! ke backend HTTP engine di `127.0.0.1:<port server>`. Engine tetap
//! HTTP biasa; yang berubah hanya jalur masuknya. Konsekuensi jujur:
//! backend melihat request HTTP (header `Host` apa adanya dari browser,
//! tanpa `X-Forwarded-Proto` dan tanpa `$_SERVER['HTTPS']` di PHP).
//!
//! Sertifikat dibuat di aplikasi per server (rcgen, ECDSA P-256):
//! satu CA lokal self-signed (CA:TRUE, dapat dipasang manual sebagai
//! CA tepercaya di perangkat lain) yang menandatangani sertifikat
//! leaf server dengan SAN `localhost`, `127.0.0.1`, `::1`, dan IP LAN
//! perangkat saat sertifikat dibuat. Pola CA+leaf ini wajib: verifier
//! modern (rustls-webpki, browser) menolak sertifikat CA dipakai
//! langsung sebagai leaf. Kunci privat CA dan leaf hanya tersimpan di
//! `<data_dir>/https/<server_id>/` (izin 0600, folder 0700) dan tidak
//! pernah diekspor; yang diekspor hanya sertifikat publik CA.
//! Browser menampilkan peringatan self-signed sampai sertifikat
//! dipasang/dipercaya manual — itu batas jujurnya, bukan bug.
//!
//! Status HTTPS tidak mengarang sehat: proxy hanya dinyatakan
//! `running` setelah bind berhasil DAN probe HTTPS nyata (handshake
//! TLS terverifikasi terhadap sertifikat server ini + GET /) menjawab
//! HTTP. Supervisi kesehatan engine tetap mem-probe backend HTTP
//! internal seperti sebelumnya.

use crate::process::ServerRow;
use crate::state::{app_log, AppState};
use crate::util::now_iso;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Metadata sertifikat publik satu server (tanpa kunci privat).
#[derive(Debug, Clone)]
pub struct CertInfo {
    pub fingerprint: String,
    pub sans: Vec<String>,
    pub created_at: String,
    pub cert_pem: String,
    pub cert_der: Vec<u8>,
}

pub fn cert_dir(data_dir: &Path, server_id: &str) -> PathBuf {
    data_dir.join("https").join(server_id)
}

/// Port HTTPS usulan dari port HTTP: port+443 (8080 -> 8523), atau
/// port-443 bila hasil tambah melewati 65535.
pub fn default_https_port(http_port: i64) -> i64 {
    if http_port + 443 <= 65535 {
        http_port + 443
    } else {
        http_port - 443
    }
}

/// SAN sertifikat: localhost, loopback v4/v6, dan IP LAN saat dibuat.
pub fn cert_sans(lan_ip: Option<&str>) -> Vec<String> {
    let mut sans = vec![
        "localhost".to_string(),
        "127.0.0.1".to_string(),
        "::1".to_string(),
    ];
    if let Some(ip) = lan_ip.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if !sans.iter().any(|s| s == ip) {
            sans.push(ip.to_string());
        }
    }
    sans
}

/// Fingerprint SHA-256 sertifikat DER, format kolon heksadesimal huruf
/// besar seperti yang ditampilkan browser.
pub fn fingerprint_of(cert_der: &[u8]) -> String {
    let digest = Sha256::digest(cert_der);
    digest
        .iter()
        .map(|b| format!("{:02X}", b))
        .collect::<Vec<_>>()
        .join(":")
}

/// Dekode base64 standar (dengan padding) — cukup untuk isi PEM.
fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Result<u32, String> {
        match c {
            b'A'..=b'Z' => Ok((c - b'A') as u32),
            b'a'..=b'z' => Ok((c - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((c - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("Karakter base64 tidak valid: {}", c as char)),
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        if chunk.len() < 2 {
            return Err("Base64 terpotong".to_string());
        }
        let mut acc: u32 = 0;
        let mut n = 0usize;
        for &c in chunk {
            if c == b'=' {
                break;
            }
            acc = (acc << 6) | val(c)?;
            n += 1;
        }
        match n {
            2 => out.push((acc >> 4) as u8),
            3 => {
                out.push((acc >> 10) as u8);
                out.push((acc >> 2) as u8);
            }
            4 => {
                out.push((acc >> 16) as u8);
                out.push((acc >> 8) as u8);
                out.push(acc as u8);
            }
            _ => return Err("Base64 tidak valid".to_string()),
        }
    }
    Ok(out)
}

/// Ambil DER dari blok PEM pertama berlabel `label`.
pub fn pem_to_der(pem: &str, label: &str) -> Result<Vec<u8>, String> {
    let begin = format!("-----BEGIN {}-----", label);
    let end = format!("-----END {}-----", label);
    let start = pem
        .find(&begin)
        .ok_or_else(|| format!("Blok PEM {} tidak ditemukan", label))?
        + begin.len();
    let stop = pem[start..]
        .find(&end)
        .ok_or_else(|| format!("Akhir blok PEM {} tidak ditemukan", label))?
        + start;
    base64_decode(&pem[start..stop])
}

fn write_private_file(path: &Path, contents: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("Gagal menulis {}: {}", path.display(), e))?;
        f.write_all(contents.as_bytes())
            .map_err(|e| format!("Gagal menulis {}: {}", path.display(), e))?;
        // File yang sudah ada bisa berizin lebih longgar; ketatkan.
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, contents)
            .map_err(|e| format!("Gagal menulis {}: {}", path.display(), e))
    }
}

/// Buat pasangan kunci + sertifikat self-signed baru dan simpan ke
/// folder sertifikat server. Mengganti sertifikat lama bila ada.
fn generate_cert(data_dir: &Path, server_id: &str, lan_ip: Option<&str>) -> Result<CertInfo, String> {
    let dir = cert_dir(data_dir, server_id);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Gagal membuat folder sertifikat {}: {}", dir.display(), e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        if let Some(parent) = dir.parent() {
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let sans = cert_sans(lan_ip);
    let now = chrono::Utc::now();
    let not_before = now - chrono::Duration::days(1);
    let not_after = now + chrono::Duration::days(730);
    let ymd = |dt: chrono::DateTime<chrono::Utc>| {
        rcgen::date_time_ymd(
            dt.format("%Y").to_string().parse().unwrap_or(2025),
            dt.format("%m").to_string().parse().unwrap_or(1),
            dt.format("%d").to_string().parse().unwrap_or(1),
        )
    };
    // CA lokal self-signed: inilah sertifikat publik yang diekspor dan
    // dipasang manual di perangkat lain; fingerprint-nya ditampilkan.
    let ca_key = rcgen::KeyPair::generate()
        .map_err(|e| format!("Gagal membuat kunci privat CA: {}", e))?;
    let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new())
        .map_err(|e| format!("Parameter CA tidak valid: {}", e))?;
    ca_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "WebForge Mobile CA lokal");
    ca_params
        .distinguished_name
        .push(rcgen::DnType::OrganizationName, "Faza X TCP");
    ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![
        rcgen::KeyUsagePurpose::DigitalSignature,
        rcgen::KeyUsagePurpose::KeyCertSign,
        rcgen::KeyUsagePurpose::CrlSign,
    ];
    ca_params.use_authority_key_identifier_extension = true;
    ca_params.not_before = ymd(not_before);
    ca_params.not_after = ymd(not_after);
    let ca_cert = ca_params
        .self_signed(&ca_key)
        .map_err(|e| format!("Gagal membuat CA self-signed: {}", e))?;
    // Leaf server yang ditandatangani CA di atas, SAN sesuai alamat.
    let leaf_key = rcgen::KeyPair::generate()
        .map_err(|e| format!("Gagal membuat kunci privat server: {}", e))?;
    let mut leaf_params = rcgen::CertificateParams::new(sans.clone())
        .map_err(|e| format!("Parameter sertifikat tidak valid: {}", e))?;
    leaf_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "WebForge Mobile HTTPS lokal");
    leaf_params
        .distinguished_name
        .push(rcgen::DnType::OrganizationName, "Faza X TCP");
    leaf_params.is_ca = rcgen::IsCa::ExplicitNoCa;
    leaf_params.key_usages = vec![
        rcgen::KeyUsagePurpose::DigitalSignature,
        rcgen::KeyUsagePurpose::KeyEncipherment,
    ];
    leaf_params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    leaf_params.use_authority_key_identifier_extension = true;
    leaf_params.not_before = ymd(not_before);
    leaf_params.not_after = ymd(not_after);
    let leaf_cert = leaf_params
        .signed_by(&leaf_key, &ca_cert, &ca_key)
        .map_err(|e| format!("Gagal menandatangani sertifikat server: {}", e))?;
    let ca_pem = ca_cert.pem();
    let ca_der = ca_cert.der().to_vec();
    let created_at = now_iso();
    std::fs::write(dir.join("ca.pem"), &ca_pem)
        .map_err(|e| format!("Gagal menulis ca.pem: {}", e))?;
    write_private_file(&dir.join("ca-key.pem"), &ca_key.serialize_pem())?;
    std::fs::write(dir.join("cert.pem"), leaf_cert.pem())
        .map_err(|e| format!("Gagal menulis cert.pem: {}", e))?;
    write_private_file(&dir.join("key.pem"), &leaf_key.serialize_pem())?;
    let meta = serde_json::json!({
        "sans": sans,
        "created_at": created_at,
    });
    std::fs::write(dir.join("meta.json"), meta.to_string())
        .map_err(|e| format!("Gagal menulis meta.json sertifikat: {}", e))?;
    Ok(CertInfo {
        fingerprint: fingerprint_of(&ca_der),
        sans,
        created_at,
        cert_pem: ca_pem,
        cert_der: ca_der,
    })
}

/// Muat metadata sertifikat yang sudah ada; None bila belum dibuat.
pub fn load_cert_info(data_dir: &Path, server_id: &str) -> Option<CertInfo> {
    let dir = cert_dir(data_dir, server_id);
    // CertInfo adalah sertifikat publik CA (yang diekspor/dipasang).
    let cert_pem = std::fs::read_to_string(dir.join("ca.pem")).ok()?;
    if !dir.join("ca-key.pem").is_file()
        || !dir.join("cert.pem").is_file()
        || !dir.join("key.pem").is_file()
    {
        return None;
    }
    let cert_der = pem_to_der(&cert_pem, "CERTIFICATE").ok()?;
    let (sans, created_at) = std::fs::read_to_string(dir.join("meta.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .map(|v| {
            let sans = v
                .get("sans")
                .and_then(|s| s.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let created = v
                .get("created_at")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_string();
            (sans, created)
        })
        .unwrap_or_default();
    Some(CertInfo {
        fingerprint: fingerprint_of(&cert_der),
        sans,
        created_at,
        cert_pem,
        cert_der,
    })
}

/// Sertifikat server: pakai yang ada, buat baru bila belum ada.
pub fn ensure_cert(data_dir: &Path, server_id: &str, lan_ip: Option<&str>) -> Result<CertInfo, String> {
    match load_cert_info(data_dir, server_id) {
        Some(info) => Ok(info),
        None => generate_cert(data_dir, server_id, lan_ip),
    }
}

/// Buat ulang sertifikat (kunci baru, fingerprint berubah) dengan SAN
/// terkini — mis. setelah IP LAN perangkat berubah.
pub fn regenerate_cert(data_dir: &Path, server_id: &str, lan_ip: Option<&str>) -> Result<CertInfo, String> {
    generate_cert(data_dir, server_id, lan_ip)
}

/// Simpan metadata sertifikat ke baris server agar UI menampilkannya
/// tanpa membaca file setiap request.
pub async fn store_cert_meta(pool: &sqlx::SqlitePool, server_id: &str, info: &CertInfo) {
    let _ = sqlx::query(
        "UPDATE server_instances SET https_cert_fingerprint=?1, https_cert_sans=?2, https_cert_created_at=?3, updated_at=?4 WHERE id=?5",
    )
    .bind(&info.fingerprint)
    .bind(info.sans.join(", "))
    .bind(&info.created_at)
    .bind(now_iso())
    .bind(server_id)
    .execute(pool)
    .await;
}

async fn set_https_status(pool: &sqlx::SqlitePool, server_id: &str, status: &str, error: Option<&str>) {
    let _ = sqlx::query(
        "UPDATE server_instances SET https_status=?1, https_error=?2, updated_at=?3 WHERE id=?4",
    )
    .bind(status)
    .bind(error)
    .bind(now_iso())
    .bind(server_id)
    .execute(pool)
    .await;
}

fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    // ring dipilih sadar: cross-compile Android ringan tanpa
    // aws-lc-rs/cmake. Peringatan deprecation soal post-quantum
    // tidak relevan untuk HTTPS lokal ini.
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

/// ServerConfig rustls dari cert/key PEM di folder sertifikat server.
pub(crate) fn selftest_server_config(
    data_dir: &Path,
    server_id: &str,
) -> Result<Arc<rustls::ServerConfig>, String> {
    server_config(data_dir, server_id)
}

fn server_config(data_dir: &Path, server_id: &str) -> Result<Arc<rustls::ServerConfig>, String> {
    let dir = cert_dir(data_dir, server_id);
    let cert_pem = std::fs::read_to_string(dir.join("cert.pem"))
        .map_err(|e| format!("Sertifikat HTTPS tidak terbaca: {}", e))?;
    let ca_pem = std::fs::read_to_string(dir.join("ca.pem"))
        .map_err(|e| format!("Sertifikat CA HTTPS tidak terbaca: {}", e))?;
    let key_pem = std::fs::read_to_string(dir.join("key.pem"))
        .map_err(|e| format!("Kunci privat HTTPS tidak terbaca: {}", e))?;
    let cert_der = pem_to_der(&cert_pem, "CERTIFICATE")?;
    let ca_der = pem_to_der(&ca_pem, "CERTIFICATE")?;
    let key_der = pem_to_der(&key_pem, "PRIVATE KEY")?;
    let mut config = rustls::ServerConfig::builder_with_provider(ring_provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("Konfigurasi TLS tidak valid: {}", e))?
        .with_no_client_auth()
        .with_single_cert(
            // Rantai leaf + CA agar klien yang mempercayai CA lokal
            // dapat membangun jalur verifikasi.
            vec![
                CertificateDer::from(cert_der),
                CertificateDer::from(ca_der),
            ],
            PrivateKeyDer::Pkcs8(key_der.into()),
        )
        .map_err(|e| format!("Sertifikat/kunci HTTPS ditolak rustls: {}", e))?;
    // Backend hanya HTTP/1.1; jangan tawarkan h2 yang tidak dilayani.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// ClientConfig yang mempercayai tepat satu sertifikat (probe/self-test).
fn client_config(cert_der: &[u8]) -> Result<Arc<rustls::ClientConfig>, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from(cert_der.to_vec()))
        .map_err(|e| format!("Sertifikat tidak dapat dijadikan trust anchor probe: {}", e))?;
    let mut config = rustls::ClientConfig::builder_with_provider(ring_provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("Konfigurasi TLS klien tidak valid: {}", e))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// GET / lewat HTTPS dengan verifikasi sertifikat terhadap `cert_der`
/// dan nama/IP `server_name`. Mengembalikan seluruh respons teks.
pub async fn https_get(
    host: &str,
    port: u16,
    cert_der: &[u8],
    server_name: &str,
) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let connector = tokio_rustls::TlsConnector::from(client_config(cert_der)?);
    let name = ServerName::try_from(server_name.to_string())
        .map_err(|_| format!("Nama server TLS tidak valid: {}", server_name))?;
    let tcp = tokio::time::timeout(
        Duration::from_millis(2500),
        tokio::net::TcpStream::connect((host, port)),
    )
    .await
    .map_err(|_| format!("Timeout koneksi TCP ke {}:{}", host, port))?
    .map_err(|e| format!("Koneksi TCP ke {}:{} gagal: {}", host, port, e))?;
    let mut tls = tokio::time::timeout(Duration::from_millis(2500), connector.connect(name, tcp))
        .await
        .map_err(|_| "Timeout handshake TLS".to_string())?
        .map_err(|e| format!("Handshake TLS gagal: {}", e))?;
    let req = format!(
        "GET / HTTP/1.0\r\nHost: {}:{}\r\nConnection: close\r\n\r\n",
        server_name, port
    );
    tls.write_all(req.as_bytes())
        .await
        .map_err(|e| format!("Gagal mengirim request HTTPS: {}", e))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match tokio::time::timeout(Duration::from_millis(2500), tls.read(&mut chunk)).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 262_144 {
                    break;
                }
            }
            Ok(Err(e)) => return Err(format!("Gagal membaca respons HTTPS: {}", e)),
            Err(_) => return Err("Timeout membaca respons HTTPS".to_string()),
        }
    }
    if buf.is_empty() {
        return Err("Koneksi HTTPS ditutup tanpa respons HTTP".to_string());
    }
    Ok(String::from_utf8_lossy(&buf).to_string())
}

/// Probe HTTPS nyata: handshake terverifikasi + GET /; status HTTP apa
/// pun membuktikan proxy TLS menjawab (kesehatan backend dinilai
/// supervisi HTTP internal, bukan di sini).
pub async fn probe_https(port: u16, cert_der: &[u8]) -> Result<u16, String> {
    let body = https_get("127.0.0.1", port, cert_der, "localhost").await?;
    crate::process::parse_http_status(&body)
        .ok_or_else(|| "Respons HTTPS bukan HTTP yang valid".to_string())
}

/// Loop accept proxy TLS: dekripsi lalu teruskan aliran ke backend
/// HTTP `127.0.0.1:backend_port` apa adanya (copy_bidirectional).
pub async fn run_proxy_listener(
    listener: tokio::net::TcpListener,
    config: Arc<rustls::ServerConfig>,
    backend_port: u16,
) {
    let acceptor = tokio_rustls::TlsAcceptor::from(config);
    let semaphore = Arc::new(tokio::sync::Semaphore::new(64));
    loop {
        let (tcp, _peer) = match listener.accept().await {
            Ok(v) => v,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let permit = match semaphore.clone().try_acquire_owned() {
            Ok(p) => p,
            Err(_) => continue, // penuh: tutup koneksi baru
        };
        let acceptor = acceptor.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let tls = match tokio::time::timeout(Duration::from_secs(10), acceptor.accept(tcp)).await {
                Ok(Ok(tls)) => tls,
                _ => return,
            };
            let mut tls = tls;
            let backend = tokio::time::timeout(
                Duration::from_secs(5),
                tokio::net::TcpStream::connect(("127.0.0.1", backend_port)),
            )
            .await;
            let mut backend = match backend {
                Ok(Ok(stream)) => stream,
                _ => {
                    use tokio::io::AsyncWriteExt;
                    let body = "502 Bad Gateway: backend HTTP server tidak menjawab. \
                                Periksa status server di WebForge Mobile.\n";
                    let resp = format!(
                        "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = tls.write_all(resp.as_bytes()).await;
                    let _ = tls.shutdown().await;
                    return;
                }
            };
            let _ = tokio::io::copy_bidirectional(&mut tls, &mut backend).await;
        });
    }
}

/// True bila task proxy HTTPS server ini masih hidup di core.
pub async fn proxy_running(state: &AppState, server_id: &str) -> bool {
    let proxies = state.https_proxies.lock().await;
    proxies
        .get(server_id)
        .map(|h| !h.is_finished())
        .unwrap_or(false)
}

/// Mulai proxy HTTPS server (bind mengikuti bind_lan server, backend
/// HTTP di port server). Hanya dinyatakan running setelah probe HTTPS
/// nyata menjawab; kegagalan dicatat di https_status/https_error.
pub async fn start_proxy(state: &AppState, server: &ServerRow) -> Result<CertInfo, String> {
    let https_port = server
        .https_port
        .and_then(|p| u16::try_from(p).ok())
        .ok_or_else(|| "Port HTTPS belum diatur".to_string())?;
    let result = start_proxy_inner(state, server, https_port).await;
    match &result {
        Ok(info) => {
            set_https_status(&state.pool, &server.id, "running", None).await;
            app_log(
                &state.pool,
                "server",
                "info",
                &format!(
                    "HTTPS lokal aktif di port {} (proxy TLS core -> HTTP 127.0.0.1:{}). Fingerprint sertifikat self-signed: {}",
                    https_port, server.port, info.fingerprint
                ),
                Some(&server.id),
            )
            .await;
        }
        Err(msg) => {
            set_https_status(&state.pool, &server.id, "error", Some(msg)).await;
            app_log(
                &state.pool,
                "server",
                "error",
                &format!("HTTPS lokal gagal dimulai: {}", msg),
                Some(&server.id),
            )
            .await;
        }
    }
    result
}

async fn start_proxy_inner(
    state: &AppState,
    server: &ServerRow,
    https_port: u16,
) -> Result<CertInfo, String> {
    let lan_ip = crate::network::lan_ip();
    let info = ensure_cert(&state.config.data_dir, &server.id, lan_ip.as_deref())?;
    store_cert_meta(&state.pool, &server.id, &info).await;
    let config = server_config(&state.config.data_dir, &server.id)?;
    let host = if server.bind_lan { "0.0.0.0" } else { "127.0.0.1" };
    let listener = tokio::net::TcpListener::bind((host, https_port))
        .await
        .map_err(|e| {
            format!(
                "Port HTTPS {} tidak dapat di-bind di {}: {} (mungkin sudah dipakai proses lain)",
                https_port, host, e
            )
        })?;
    let backend_port = u16::try_from(server.port).map_err(|_| "Port server tidak valid".to_string())?;
    let handle = tokio::spawn(run_proxy_listener(listener, config, backend_port));
    {
        let mut proxies = state.https_proxies.lock().await;
        if let Some(old) = proxies.insert(server.id.clone(), handle.abort_handle()) {
            old.abort();
        }
    }
    // Verifikasi nyata sebelum mengklaim running: handshake TLS
    // terverifikasi terhadap sertifikat ini + respons HTTP.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    let mut last_err: String;
    loop {
        match probe_https(https_port, &info.cert_der).await {
            Ok(_status) => return Ok(info),
            Err(e) => last_err = e,
        }
        if tokio::time::Instant::now() >= deadline {
            stop_proxy(state, &server.id).await;
            return Err(format!(
                "Proxy HTTPS di port {} tidak menjawab probe TLS dalam 4 detik: {}",
                https_port, last_err
            ));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Hentikan proxy HTTPS server (pengaturan https_enabled tidak diubah).
pub async fn stop_proxy(state: &AppState, server_id: &str) {
    if let Some(handle) = state.https_proxies.lock().await.remove(server_id) {
        handle.abort();
    }
    set_https_status(&state.pool, server_id, "off", None).await;
}

/// Pastikan proxy hidup bila HTTPS aktif dan server berjalan; dipakai
/// supervisi kesehatan untuk memulihkan task proxy yang mati. Status
/// `error` tidak dicoba ulang diam-diam — pengguna memperbaikinya
/// lewat toggle/restart agar kegagalan tidak berputar di log.
pub async fn ensure_proxy(state: &AppState, server: &ServerRow) {
    if !server.https_enabled || server.https_status != "running" {
        return;
    }
    if proxy_running(state, &server.id).await {
        return;
    }
    app_log(
        &state.pool,
        "server",
        "warn",
        "Task proxy HTTPS berhenti tak terduga; supervisi kesehatan memulihkannya",
        Some(&server.id),
    )
    .await;
    let _ = start_proxy(state, server).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("wf-https-{}-{}-{}", tag, std::process::id(), nanos));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn default_https_port_and_sans() {
        assert_eq!(default_https_port(8080), 8523);
        assert_eq!(default_https_port(65500), 65057);
        let sans = cert_sans(Some("192.168.1.20"));
        assert_eq!(sans, vec!["localhost", "127.0.0.1", "::1", "192.168.1.20"]);
        assert_eq!(cert_sans(None).len(), 3);
        assert_eq!(cert_sans(Some("127.0.0.1")).len(), 3);
    }

    #[test]
    fn pem_round_trip_and_base64() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGVsbG8td29ybGQ=").unwrap(), b"hello-world");
        assert!(base64_decode("!!!").is_err());
        let pem = "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n";
        assert_eq!(pem_to_der(pem, "CERTIFICATE").unwrap(), b"hello");
        assert!(pem_to_der(pem, "PRIVATE KEY").is_err());
    }

    #[test]
    fn cert_generation_permissions_and_fingerprint() {
        let data = temp_dir("cert");
        let info = ensure_cert(&data, "srv1", Some("192.168.1.20")).unwrap();
        assert!(info.sans.contains(&"192.168.1.20".to_string()));
        assert_eq!(info.fingerprint, fingerprint_of(&info.cert_der));
        assert_eq!(info.fingerprint.split(':').count(), 32);
        assert!(info.cert_pem.contains("BEGIN CERTIFICATE"));
        // ensure kedua memakai sertifikat yang sama (fingerprint stabil).
        let again = ensure_cert(&data, "srv1", Some("10.0.0.5")).unwrap();
        assert_eq!(again.fingerprint, info.fingerprint);
        // regenerate mengganti fingerprint.
        let regen = regenerate_cert(&data, "srv1", Some("10.0.0.5")).unwrap();
        assert_ne!(regen.fingerprint, info.fingerprint);
        assert!(regen.sans.contains(&"10.0.0.5".to_string()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for key_file in ["key.pem", "ca-key.pem"] {
                let mode = std::fs::metadata(cert_dir(&data, "srv1").join(key_file))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o600, "{} harus 0600", key_file);
            }
            let key_mode = std::fs::metadata(cert_dir(&data, "srv1").join("key.pem"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(key_mode, 0o600, "kunci privat harus 0600");
            let dir_mode = std::fs::metadata(cert_dir(&data, "srv1"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700, "folder sertifikat harus 0700");
        }
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn tls_proxy_serves_backend_marker_with_verified_cert() {
        // Backend HTTP polos di loopback.
        let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_port = backend.local_addr().unwrap().port();
        let backend_task = tokio::spawn(async move {
            loop {
                let (mut stream, _) = match backend.accept().await {
                    Ok(v) => v,
                    Err(_) => return,
                };
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf).await;
                    let body = "MARKER-HTTPS-OK";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });
        let data = temp_dir("proxy");
        let info = ensure_cert(&data, "srv-proxy", None).unwrap();
        let config = server_config(&data, "srv-proxy").unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let https_port = listener.local_addr().unwrap().port();
        let proxy_task = tokio::spawn(run_proxy_listener(listener, config, backend_port));

        // Verifikasi terhadap sertifikat yang dibuat: marker terbaca.
        let body = https_get("127.0.0.1", https_port, &info.cert_der, "localhost")
            .await
            .unwrap();
        assert!(body.contains("MARKER-HTTPS-OK"), "respons: {}", body);
        assert_eq!(probe_https(https_port, &info.cert_der).await.unwrap(), 200);
        // IP SAN juga terverifikasi.
        let body_ip = https_get("127.0.0.1", https_port, &info.cert_der, "127.0.0.1")
            .await
            .unwrap();
        assert!(body_ip.contains("MARKER-HTTPS-OK"));
        // Sertifikat lain harus ditolak verifikasi.
        let other = ensure_cert(&data, "srv-lain", None).unwrap();
        assert!(
            https_get("127.0.0.1", https_port, &other.cert_der, "localhost")
                .await
                .is_err(),
            "sertifikat asing tidak boleh terverifikasi"
        );
        proxy_task.abort();
        backend_task.abort();
        std::fs::remove_dir_all(&data).ok();
    }
}
