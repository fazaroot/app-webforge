use crate::process::{start_server, stop_server, ServerRow};
use crate::state::AppState;
use crate::util::{db_err, new_id, now_iso, ApiError, ApiResult};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;

#[derive(Serialize)]
pub struct ServerOut {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub engine: String,
    pub port: i64,
    pub bind_lan: bool,
    pub document_root: String,
    pub status: String,
    pub pid: Option<i64>,
    pub started_at: Option<String>,
    pub uptime_seconds: i64,
    pub url_local: String,
    pub url_lan: Option<String>,
    pub error_message: Option<String>,
    pub in_process: bool,
    pub config_text: Option<String>,
    pub proxy_port: Option<i64>,
    pub command: Option<String>,
    pub backend_port: Option<i64>,
    pub warning_message: Option<String>,
    pub last_health_at: Option<String>,
    pub last_health_status: Option<i64>,
    pub last_health_error: Option<String>,
    pub last_health_target: Option<String>,
    pub health_failures: i64,
    pub auto_restart_count: i64,
    /// Pilihan versi PHP server (None = warisi proyek/default).
    pub php_version: Option<String>,
    /// "php-fpm" | "proxy" | null.
    pub backend_kind: Option<String>,
    /// Document root baru yang menunggu restart (edit saat berjalan).
    pub pending_document_root: Option<String>,
    /// HTTPS lokal (proxy TLS core, sertifikat self-signed per server).
    pub https_enabled: bool,
    pub https_port: Option<i64>,
    /// 'off' | 'running' | 'error'.
    pub https_status: String,
    pub https_error: Option<String>,
    pub https_url_local: Option<String>,
    pub https_url_lan: Option<String>,
    pub https_cert_fingerprint: Option<String>,
    pub https_cert_sans: Option<String>,
    pub https_cert_created_at: Option<String>,
}

pub fn server_out(row: &sqlx::sqlite::SqliteRow) -> ServerOut {
    let port: i64 = row.get("port");
    let bind_lan: bool = row.get::<i64, _>("bind_lan") != 0;
    let status: String = row.get("status");
    let started_at: Option<String> = row.get("started_at");
    let uptime = if status == "running" || status == "degraded" {
        started_at
            .as_ref()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds().max(0))
            .unwrap_or(0)
    } else {
        0
    };
    let url_lan = if bind_lan {
        crate::network::lan_ip().map(|ip| format!("http://{}:{}", ip, port))
    } else {
        None
    };
    let stored_warning: Option<String> = row.try_get("warning_message").ok().flatten();
    let warning_message = stored_warning.or_else(|| {
        let project_path: String = row.try_get("project_path").unwrap_or_default();
        if project_path.is_empty() {
            return None;
        }
        let document_root: String = row.get("document_root");
        let doc_root = crate::util::resolve_inside(
            &std::path::PathBuf::from(&project_path),
            &document_root,
            true,
        )
        .ok()?;
        let port_of = |col: &str| {
            row.try_get::<Option<i64>, _>(col)
                .ok()
                .flatten()
                .and_then(|p| u16::try_from(p).ok())
        };
        crate::process::docroot_warning(
            &row.get::<String, _>("engine"),
            &std::path::PathBuf::from(project_path),
            &doc_root,
            port_of("proxy_port"),
            port_of("backend_port"),
        )
    });
    let https_enabled: bool = row.try_get::<i64, _>("https_enabled").unwrap_or(0) != 0;
    let https_port: Option<i64> = row.try_get("https_port").ok().flatten();
    let https_url_local = https_port.map(|p| format!("https://127.0.0.1:{}", p));
    let https_url_lan = if bind_lan {
        https_port.and_then(|p| crate::network::lan_ip().map(|ip| format!("https://{}:{}", ip, p)))
    } else {
        None
    };
    ServerOut {
        id: row.get("id"),
        project_id: row.get("project_id"),
        project_name: row.try_get("project_name").unwrap_or_default(),
        engine: row.get("engine"),
        port,
        bind_lan,
        document_root: row.get("document_root"),
        status,
        pid: row.get("pid"),
        started_at,
        uptime_seconds: uptime,
        url_local: format!("http://127.0.0.1:{}", port),
        url_lan,
        error_message: row.get("error_message"),
        in_process: row.get::<i64, _>("in_process") != 0,
        config_text: row.try_get("config_text").ok().flatten(),
        proxy_port: row.try_get("proxy_port").ok().flatten(),
        command: row.try_get("command").ok().flatten(),
        backend_port: row.try_get("backend_port").ok().flatten(),
        warning_message,
        last_health_at: row.try_get("last_health_at").ok().flatten(),
        last_health_status: row.try_get("last_health_status").ok().flatten(),
        last_health_error: row.try_get("last_health_error").ok().flatten(),
        last_health_target: row.try_get("last_health_target").ok().flatten(),
        health_failures: row.try_get("health_failures").unwrap_or(0),
        auto_restart_count: row.try_get("auto_restart_count").unwrap_or(0),
        php_version: row.try_get("php_version").ok().flatten(),
        backend_kind: row
            .try_get::<Option<String>, _>("backend_kind")
            .ok()
            .flatten()
            .or_else(|| {
                // Baris lama sebelum kolom backend_kind terisi.
                if row.try_get::<Option<i64>, _>("proxy_port").ok().flatten().is_some() {
                    Some("proxy".to_string())
                } else {
                    None
                }
            }),
        pending_document_root: row.try_get("pending_document_root").ok().flatten(),
        https_enabled,
        https_port,
        https_status: row
            .try_get::<String, _>("https_status")
            .unwrap_or_else(|_| "off".to_string()),
        https_error: row.try_get("https_error").ok().flatten(),
        https_url_local,
        https_url_lan,
        https_cert_fingerprint: row.try_get("https_cert_fingerprint").ok().flatten(),
        https_cert_sans: row.try_get("https_cert_sans").ok().flatten(),
        https_cert_created_at: row.try_get("https_cert_created_at").ok().flatten(),
    }
}

const SERVER_SELECT: &str = "SELECT s.*, p.name AS project_name, p.path AS project_path, p.php_version AS project_php_version FROM server_instances s JOIN projects p ON p.id = s.project_id";

pub async fn get_server_row(pool: &sqlx::SqlitePool, id: &str) -> ApiResult<sqlx::sqlite::SqliteRow> {
    sqlx::query(&format!("{} WHERE s.id=?1", SERVER_SELECT))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(db_err)?
        .ok_or_else(|| ApiError::not_found("Server tidak ditemukan"))
}

pub async fn list_servers(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(&format!("{} ORDER BY s.created_at DESC", SERVER_SELECT))
        .fetch_all(&state.pool)
        .await
        .map_err(db_err)?;
    let out: Vec<Value> = rows.iter().map(|r| serde_json::to_value(server_out(r)).unwrap()).collect();
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
pub struct CreateServer {
    pub project_id: String,
    pub engine: String,
    pub port: i64,
    pub bind_lan: Option<bool>,
    pub document_root: Option<String>,
    pub proxy_port: Option<i64>,
    pub command: Option<String>,
    /// Pilihan versi PHP server; kosong = warisi proyek.
    pub php_version: Option<String>,
    /// HTTPS lokal sejak dibuat (proxy TLS core, self-signed).
    pub https_enabled: Option<bool>,
    pub https_port: Option<i64>,
}

pub async fn create_server(
    State(state): State<AppState>,
    Json(body): Json<CreateServer>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let project = super::projects::get_project_row(&state.pool, &body.project_id).await?;
    let php_version = crate::php::validate_php_version_choice(body.php_version.as_deref())
        .map_err(ApiError::bad_request)?;
    let project_php_version: Option<String> =
        project.try_get("php_version").ok().flatten();
    let effective_php_version = php_version
        .clone()
        .or_else(|| project_php_version.clone());
    if body.engine == "php" {
        if let Err(e) = crate::php::resolve_php(
            state.native_lib_dir.as_deref(),
            effective_php_version.as_deref(),
        )
        .await
        {
            return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, e));
        }
    } else if body.engine != "static" {
        let runtimes = crate::runtime::runtimes_cached(&state, false).await;
        let available = runtimes.iter().any(|r| r.id == body.engine && r.available);
        if !available {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("Runtime {} belum tersedia", body.engine),
            ));
        }
    }
    if let Some(proxy_port) = body.proxy_port {
        if !(1..=65535).contains(&proxy_port) || proxy_port == body.port {
            return Err(ApiError::bad_request("proxy_port tidak valid"));
        }
    }
    if !(1024..=65535).contains(&body.port) {
        return Err(ApiError::bad_request("Port harus antara 1024 dan 65535"));
    }
    let https_enabled = body.https_enabled.unwrap_or(false);
    let https_port = if https_enabled {
        Some(body.https_port.unwrap_or_else(|| crate::https::default_https_port(body.port)))
    } else {
        body.https_port
    };
    if let Some(hp) = https_port {
        validate_https_port(&state, None, body.port, body.proxy_port, hp).await?;
    }
    let project_path: String = project.get("path");
    let default_docroot: String = project.get("document_root");
    let document_root = body.document_root.unwrap_or(default_docroot);
    // validate docroot inside project
    let doc_root = crate::util::resolve_inside(
        &std::path::PathBuf::from(&project_path),
        &document_root,
        true,
    )
    .map_err(|e| ApiError::bad_request(format!("Document root tidak valid: {}", e.message)))?;
    // Komposit PHP-FPM (Nginx/Caddy/Apache + proyek PHP tanpa proxy
    // eksplisit): versi PHP efektif dan binary FPM-nya wajib ada.
    if matches!(body.engine.as_str(), "nginx" | "caddy" | "apache")
        && body.proxy_port.is_none()
        && crate::process::is_php_project(&std::path::PathBuf::from(&project_path), &doc_root)
    {
        match crate::php::resolve_php(
            state.native_lib_dir.as_deref(),
            effective_php_version.as_deref(),
        )
        .await
        {
            Ok(resolved) if resolved.fpm_binary.is_some() => {}
            Ok(resolved) => {
                return Err(ApiError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!(
                        "Mode komposit PHP-FPM membutuhkan binary PHP-FPM {}, tetapi tidak ditemukan di nativeLibraryDir/PATH",
                        resolved.version
                    ),
                ));
            }
            Err(e) => {
                return Err(ApiError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("Mode komposit PHP-FPM tidak dapat dibuat: {}", e),
                ));
            }
        }
    }
    let id = new_id();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO server_instances (id, project_id, engine, port, bind_lan, document_root, status, proxy_port, command, php_version, https_enabled, https_port, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,'stopped',?7,?8,?9,?10,?11,?12,?12)",
    )
    .bind(&id)
    .bind(&body.project_id)
    .bind(&body.engine)
    .bind(body.port)
    .bind(if body.bind_lan.unwrap_or(false) { 1 } else { 0 })
    .bind(&document_root)
    .bind(body.proxy_port)
    .bind(&body.command)
    .bind(&php_version)
    .bind(if https_enabled { 1 } else { 0 })
    .bind(https_port)
    .bind(&now)
    .execute(&state.pool)
    .await
    .map_err(db_err)?;
    if https_enabled {
        // Sertifikat dibuat sekarang agar fingerprint langsung tampil;
        // kegagalan pembuatan dilaporkan apa adanya.
        let lan_ip = crate::network::lan_ip();
        match crate::https::ensure_cert(&state.config.data_dir, &id, lan_ip.as_deref()) {
            Ok(info) => crate::https::store_cert_meta(&state.pool, &id, &info).await,
            Err(e) => {
                return Err(ApiError::internal(format!(
                    "Server dibuat, tetapi sertifikat HTTPS gagal dibuat: {}",
                    e
                )))
            }
        }
    }
    let row = get_server_row(&state.pool, &id).await?;
    Ok((StatusCode::CREATED, Json(serde_json::to_value(server_out(&row)).unwrap())))
}

pub async fn get_server(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    Ok(Json(serde_json::to_value(server_out(&row)).unwrap()))
}

pub async fn delete_server(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    let status: String = row.get("status");
    if matches!(status.as_str(), "running" | "degraded" | "starting" | "stopping") {
        return Err(ApiError::conflict("Server harus dihentikan sebelum dihapus"));
    }
    crate::https::stop_proxy(&state, &id).await;
    sqlx::query("DELETE FROM server_instances WHERE id=?1")
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(db_err)?;
    // Kunci privat sertifikat server ikut dihapus bersama servernya.
    let _ = std::fs::remove_dir_all(crate::https::cert_dir(&state.config.data_dir, &id));
    Ok(Json(json!({"ok": true})))
}

fn to_server_row(row: &sqlx::sqlite::SqliteRow) -> ServerRow {
    ServerRow {
        id: row.get("id"),
        project_id: row.get("project_id"),
        engine: row.get("engine"),
        port: row.get("port"),
        bind_lan: row.get::<i64, _>("bind_lan") != 0,
        document_root: row.get("document_root"),
        status: row.get("status"),
        config_text: row.try_get("config_text").ok().flatten(),
        proxy_port: row.try_get("proxy_port").ok().flatten(),
        command: row.try_get("command").ok().flatten(),
        backend_port: row.try_get("backend_port").ok().flatten(),
        health_failures: row.try_get("health_failures").unwrap_or(0),
        auto_restart_count: row.try_get("auto_restart_count").unwrap_or(0),
        php_version: row.try_get("php_version").ok().flatten(),
        project_php_version: row.try_get("project_php_version").ok().flatten(),
        https_enabled: row.try_get::<i64, _>("https_enabled").unwrap_or(0) != 0,
        https_port: row.try_get("https_port").ok().flatten(),
        https_status: row
            .try_get::<String, _>("https_status")
            .unwrap_or_else(|_| "off".to_string()),
        pending_document_root: row.try_get("pending_document_root").ok().flatten(),
    }
}

pub async fn start(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    let status: String = row.get("status");
    if status == "running" {
        return Ok(Json(serde_json::to_value(server_out(&row)).unwrap()));
    }
    let project = super::projects::get_project_row(&state.pool, &row.get::<String, _>("project_id")).await?;
    let project_path: String = project.get("path");
    let server = to_server_row(&row);
    // start_server records honest error status internally; return instance either way
    let _ = start_server(&state, &server, &project_path).await;
    let row = get_server_row(&state.pool, &id).await?;
    Ok(Json(serde_json::to_value(server_out(&row)).unwrap()))
}

pub async fn stop(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let _ = get_server_row(&state.pool, &id).await?;
    stop_server(&state, &id).await;
    let row = get_server_row(&state.pool, &id).await?;
    Ok(Json(serde_json::to_value(server_out(&row)).unwrap()))
}

pub async fn restart(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    let status: String = row.get("status");
    if matches!(status.as_str(), "running" | "degraded" | "starting") {
        stop_server(&state, &id).await;
    }
    let row = get_server_row(&state.pool, &id).await?;
    let project = super::projects::get_project_row(&state.pool, &row.get::<String, _>("project_id")).await?;
    let project_path: String = project.get("path");
    let server = to_server_row(&row);
    let _ = start_server(&state, &server, &project_path).await;
    let row = get_server_row(&state.pool, &id).await?;
    Ok(Json(serde_json::to_value(server_out(&row)).unwrap()))
}

pub async fn test_lan(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    let server = to_server_row(&row);
    let result = crate::process::test_lan_access(&state, &server).await;
    Ok(Json(serde_json::to_value(result).unwrap()))
}

#[derive(Deserialize)]
pub struct LogsQuery {
    pub limit: Option<i64>,
}

pub async fn server_logs(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<LogsQuery>,
) -> ApiResult<Json<Value>> {
    let _ = get_server_row(&state.pool, &id).await?;
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);
    let rows = sqlx::query(
        "SELECT id, severity AS level, message, created_at FROM application_logs WHERE server_id=?1 ORDER BY created_at DESC LIMIT ?2",
    )
    .bind(&id)
    .bind(limit)
    .fetch_all(&state.pool)
    .await
    .map_err(db_err)?;
    let mut out: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>("id"),
                "level": r.get::<String, _>("level"),
                "message": r.get::<String, _>("message"),
                "created_at": r.get::<String, _>("created_at"),
            })
        })
        .collect();
    out.reverse();
    Ok(Json(json!(out)))
}


#[derive(Serialize)]
pub struct ServerConfigOut {
    pub engine: String,
    pub config_text: String,
    pub generated_config: String,
    pub config_path: String,
    pub editable: bool,
}

fn config_out(state: &AppState, server: &ServerRow, config_text: String, generated: String) -> ServerConfigOut {
    let home = crate::webservers::server_home(&state.config.data_dir, &server.id, &server.engine);
    let filename = crate::webservers::config_filename(&server.engine).unwrap_or("config");
    ServerConfigOut {
        engine: server.engine.clone(),
        config_text,
        generated_config: generated,
        config_path: home.join(filename).to_string_lossy().to_string(),
        editable: true,
    }
}

#[derive(Deserialize)]
pub struct PutConfigBody {
    pub config_text: String,
}

#[derive(Serialize)]
pub struct ValidateConfigOut {
    pub valid: bool,
    pub output: String,
}

async fn server_and_project_path(
    state: &AppState,
    server_id: &str,
) -> ApiResult<(ServerRow, String)> {
    let row = get_server_row(&state.pool, server_id).await?;
    let server = to_server_row(&row);
    let project = super::projects::get_project_row(&state.pool, &server.project_id).await?;
    Ok((server, project.get::<String, _>("path")))
}

async fn generated_config(state: &AppState, server: &ServerRow, project_path: &str) -> ApiResult<String> {
    let doc_root = crate::util::resolve_inside(
        &std::path::PathBuf::from(project_path),
        &server.document_root,
        true,
    )
    .map_err(|e| ApiError::bad_request(e.message))?;
    let proxy_port = crate::process::effective_proxy_port(server);
    let php_fpm_port = crate::process::php_fpm_backend_port(
        state,
        server,
        &std::path::PathBuf::from(project_path),
        &doc_root,
        true,
    )
    .await;
    let input = crate::webservers::WebServerInput {
        host: if server.bind_lan { "0.0.0.0".to_string() } else { "127.0.0.1".to_string() },
        port: server.port as u16,
        doc_root,
        project_path: std::path::PathBuf::from(project_path),
        data_dir: state.config.data_dir.clone(),
        server_id: server.id.clone(),
        proxy_port,
        php_fpm_port,
        custom_config: None,
    };
    match server.engine.as_str() {
        "caddy" => Ok(crate::webservers::generate_caddyfile(&input)),
        "nginx" => Ok(crate::webservers::generate_nginx_config(&input)),
        "apache" => crate::webservers::generate_httpd_config(&input).map_err(ApiError::bad_request),
        other => Err(ApiError::bad_request(format!(
            "Engine {} tidak memiliki editor konfigurasi",
            other
        ))),
    }
}

pub async fn get_config(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (server, project_path) = server_and_project_path(&state, &id).await?;
    let generated = generated_config(&state, &server, &project_path).await?;
    let out = config_out(
        &state,
        &server,
        server.config_text.clone().unwrap_or_else(|| generated.clone()),
        generated,
    );
    Ok(Json(serde_json::to_value(out).unwrap()))
}

pub async fn put_config(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PutConfigBody>,
) -> ApiResult<Json<Value>> {
    let (server, project_path) = server_and_project_path(&state, &id).await?;
    let generated = generated_config(&state, &server, &project_path).await?;
    sqlx::query("UPDATE server_instances SET config_text=?1, updated_at=?2 WHERE id=?3")
        .bind(&body.config_text)
        .bind(now_iso())
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(db_err)?;
    let out = config_out(&state, &server, body.config_text, generated);
    Ok(Json(serde_json::to_value(out).unwrap()))
}

pub async fn validate_config(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PutConfigBody>,
) -> ApiResult<Json<Value>> {
    let (server, project_path) = server_and_project_path(&state, &id).await?;
    let (valid, output) = crate::process::validate_webserver_config(
        &state,
        &server,
        &project_path,
        Some(&body.config_text),
    )
    .await
    .map_err(ApiError::bad_request)?;
    let out = ValidateConfigOut { valid, output };
    Ok(Json(serde_json::to_value(out).unwrap()))
}

pub async fn reload_server(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (server, project_path) = server_and_project_path(&state, &id).await?;
    crate::process::reload_server(&state, &server, &project_path)
        .await
        .map_err(ApiError::bad_request)?;
    let row = get_server_row(&state.pool, &id).await?;
    Ok(Json(serde_json::to_value(server_out(&row)).unwrap()))
}

// ---------------------------------------------------------------------
// v0.6.0: edit document root + HTTPS lokal per server
// ---------------------------------------------------------------------

/// Validasi port HTTPS: rentang, tidak sama dengan port HTTP/proxy
/// server ini, bukan port management core, dan tidak dipakai server
/// lain (port HTTP, HTTPS, proxy, atau backend kompositnya).
async fn validate_https_port(
    state: &AppState,
    server_id: Option<&str>,
    http_port: i64,
    proxy_port: Option<i64>,
    https_port: i64,
) -> ApiResult<()> {
    if !(1024..=65535).contains(&https_port) {
        return Err(ApiError::bad_request("Port HTTPS harus antara 1024 dan 65535"));
    }
    if https_port == http_port {
        return Err(ApiError::bad_request(
            "Port HTTPS tidak boleh sama dengan port HTTP server",
        ));
    }
    if proxy_port == Some(https_port) {
        return Err(ApiError::bad_request(
            "Port HTTPS tidak boleh sama dengan port backend reverse proxy",
        ));
    }
    if https_port == state.config.port as i64 {
        return Err(ApiError::bad_request(
            "Port HTTPS tidak boleh sama dengan port management WebForge",
        ));
    }
    let conflict: Option<String> = sqlx::query_scalar(
        "SELECT id FROM server_instances WHERE (?1 IS NULL OR id != ?1) \
         AND (port=?2 OR https_port=?2 OR proxy_port=?2 OR backend_port=?2) LIMIT 1",
    )
    .bind(server_id)
    .bind(https_port)
    .fetch_optional(&state.pool)
    .await
    .map_err(db_err)?;
    if conflict.is_some() {
        return Err(ApiError::conflict(format!(
            "Port HTTPS {} sudah dipakai server lain",
            https_port
        )));
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct PutDocumentRootBody {
    pub document_root: String,
}

/// Edit document root server yang sudah dibuat. Path harus folder yang
/// ada di dalam proyek. Server berhenti: langsung berlaku. Server
/// berjalan: disimpan sebagai pending dan berlaku pada start/restart
/// berikutnya — server berjalan tidak berubah diam-diam.
pub async fn put_document_root(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PutDocumentRootBody>,
) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    let project_path: String = row.try_get("project_path").unwrap_or_default();
    let status: String = row.get("status");
    let current: String = row.get("document_root");
    let requested = body.document_root.trim().to_string();
    let normalized = if requested.is_empty() {
        ".".to_string()
    } else {
        requested.trim_end_matches('/').to_string()
    };
    let normalized = if normalized.is_empty() {
        ".".to_string()
    } else {
        normalized
    };
    let resolved = crate::util::resolve_inside(
        &std::path::PathBuf::from(&project_path),
        &normalized,
        true,
    )
    .map_err(|e| {
        ApiError::bad_request(format!(
            "Document root '{}' tidak valid: {} (folder harus ada di dalam proyek)",
            normalized, e.message
        ))
    })?;
    if !resolved.is_dir() {
        return Err(ApiError::bad_request(format!(
            "Document root '{}' bukan folder",
            normalized
        )));
    }
    let running = matches!(status.as_str(), "running" | "degraded" | "starting");
    if running && normalized != current {
        sqlx::query(
            "UPDATE server_instances SET pending_document_root=?1, updated_at=?2 WHERE id=?3",
        )
        .bind(&normalized)
        .bind(now_iso())
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(db_err)?;
        crate::state::app_log(
            &state.pool,
            "server",
            "info",
            &format!(
                "Document root baru '{}' disimpan; berlaku setelah server di-restart (server berjalan tetap memakai '{}')",
                normalized, current
            ),
            Some(&id),
        )
        .await;
    } else {
        sqlx::query(
            "UPDATE server_instances SET document_root=?1, pending_document_root=NULL, updated_at=?2 WHERE id=?3",
        )
        .bind(&normalized)
        .bind(now_iso())
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(db_err)?;
        crate::state::app_log(
            &state.pool,
            "server",
            "info",
            &format!("Document root server diubah ke '{}'", normalized),
            Some(&id),
        )
        .await;
    }
    let row = get_server_row(&state.pool, &id).await?;
    Ok(Json(serde_json::to_value(server_out(&row)).unwrap()))
}

#[derive(Deserialize)]
pub struct PutHttpsBody {
    pub enabled: bool,
    pub https_port: Option<i64>,
}

/// Toggle HTTPS lokal per server. Sertifikat self-signed dibuat saat
/// pertama diaktifkan. Bila server sedang berjalan, proxy TLS langsung
/// dinyalakan/dimatikan/dipindah port sekarang juga; kegagalan bind
/// dilaporkan apa adanya (https_status=error) tanpa menjatuhkan HTTP.
pub async fn put_https(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PutHttpsBody>,
) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    let http_port: i64 = row.get("port");
    let proxy_port: Option<i64> = row.try_get("proxy_port").ok().flatten();
    let status: String = row.get("status");
    let running = matches!(status.as_str(), "running" | "degraded");
    let existing_port: Option<i64> = row.try_get("https_port").ok().flatten();
    let https_port = if body.enabled {
        let port = body
            .https_port
            .or(existing_port)
            .unwrap_or_else(|| crate::https::default_https_port(http_port));
        validate_https_port(&state, Some(&id), http_port, proxy_port, port).await?;
        Some(port)
    } else {
        body.https_port.or(existing_port)
    };
    sqlx::query(
        "UPDATE server_instances SET https_enabled=?1, https_port=?2, updated_at=?3 WHERE id=?4",
    )
    .bind(if body.enabled { 1 } else { 0 })
    .bind(https_port)
    .bind(now_iso())
    .bind(&id)
    .execute(&state.pool)
    .await
    .map_err(db_err)?;
    if body.enabled {
        let lan_ip = crate::network::lan_ip();
        let info = crate::https::ensure_cert(&state.config.data_dir, &id, lan_ip.as_deref())
            .map_err(ApiError::internal)?;
        crate::https::store_cert_meta(&state.pool, &id, &info).await;
    }
    if running {
        // Terapkan sekarang: hentikan proxy lama lalu nyalakan sesuai
        // pengaturan baru (atau tetap mati bila dinonaktifkan).
        crate::https::stop_proxy(&state, &id).await;
        if body.enabled {
            let row = get_server_row(&state.pool, &id).await?;
            let server = to_server_row(&row);
            if let Err(msg) = crate::https::start_proxy(&state, &server).await {
                return Err(ApiError::conflict(format!(
                    "Pengaturan HTTPS tersimpan, tetapi proxy HTTPS gagal dimulai sekarang: {}. Server HTTP tetap berjalan",
                    msg
                )));
            }
        }
    } else if !body.enabled {
        crate::https::stop_proxy(&state, &id).await;
    }
    crate::state::app_log(
        &state.pool,
        "server",
        "info",
        &if body.enabled {
            format!(
                "HTTPS lokal diaktifkan di port {}",
                https_port.unwrap_or_default()
            )
        } else {
            "HTTPS lokal dinonaktifkan".to_string()
        },
        Some(&id),
    )
    .await;
    let row = get_server_row(&state.pool, &id).await?;
    Ok(Json(serde_json::to_value(server_out(&row)).unwrap()))
}

/// Buat ulang sertifikat self-signed (kunci + fingerprint baru, SAN IP
/// LAN terkini). Proxy yang berjalan di-restart dengan sertifikat baru.
pub async fn regenerate_https_cert(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    let status: String = row.get("status");
    let running = matches!(status.as_str(), "running" | "degraded");
    let https_enabled: bool = row.try_get::<i64, _>("https_enabled").unwrap_or(0) != 0;
    let lan_ip = crate::network::lan_ip();
    let info = crate::https::regenerate_cert(&state.config.data_dir, &id, lan_ip.as_deref())
        .map_err(ApiError::internal)?;
    crate::https::store_cert_meta(&state.pool, &id, &info).await;
    crate::state::app_log(
        &state.pool,
        "server",
        "info",
        &format!(
            "Sertifikat HTTPS dibuat ulang. Fingerprint baru: {} (perangkat lain harus memasang ulang sertifikat publiknya)",
            info.fingerprint
        ),
        Some(&id),
    )
    .await;
    if running && https_enabled {
        crate::https::stop_proxy(&state, &id).await;
        let row = get_server_row(&state.pool, &id).await?;
        let server = to_server_row(&row);
        if let Err(msg) = crate::https::start_proxy(&state, &server).await {
            return Err(ApiError::conflict(format!(
                "Sertifikat baru dibuat, tetapi proxy HTTPS gagal di-restart: {}",
                msg
            )));
        }
    }
    let row = get_server_row(&state.pool, &id).await?;
    Ok(Json(serde_json::to_value(server_out(&row)).unwrap()))
}

fn cert_filename(project_name: &str, server_id: &str) -> String {
    let slug = crate::util::slugify(project_name);
    let short: String = server_id.chars().take(8).collect();
    format!("webforge-https-{}-{}.crt", slug, short)
}

/// Unduh sertifikat publik (.crt PEM) untuk dipasang manual di
/// perangkat lain. Kunci privat tidak pernah diekspor.
pub async fn get_https_cert(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::response::Response> {
    use axum::response::IntoResponse;
    let row = get_server_row(&state.pool, &id).await?;
    let project_name: String = row.try_get("project_name").unwrap_or_default();
    let info = crate::https::load_cert_info(&state.config.data_dir, &id).ok_or_else(|| {
        ApiError::not_found(
            "Sertifikat HTTPS belum dibuat; aktifkan HTTPS pada server ini terlebih dahulu",
        )
    })?;
    let filename = cert_filename(&project_name, &id);
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/x-x509-ca-cert".to_string()),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}\"", filename),
            ),
        ],
        info.cert_pem,
    )
        .into_response())
}

/// Ekspor sertifikat publik ke folder exports workspace dan kembalikan
/// PEM-nya agar UI dapat menampilkannya untuk disalin/diunduh. Hanya
/// sertifikat publik; kunci privat tetap di data dir aplikasi.
pub async fn export_https_cert(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = get_server_row(&state.pool, &id).await?;
    let project_name: String = row.try_get("project_name").unwrap_or_default();
    let info = crate::https::load_cert_info(&state.config.data_dir, &id).ok_or_else(|| {
        ApiError::not_found(
            "Sertifikat HTTPS belum dibuat; aktifkan HTTPS pada server ini terlebih dahulu",
        )
    })?;
    let filename = cert_filename(&project_name, &id);
    let exports = state.config.workspace_dir.join("exports");
    std::fs::create_dir_all(&exports)
        .map_err(|e| ApiError::internal(format!("Gagal membuat folder exports: {}", e)))?;
    let path = exports.join(&filename);
    std::fs::write(&path, &info.cert_pem)
        .map_err(|e| ApiError::internal(format!("Gagal menulis sertifikat ekspor: {}", e)))?;
    Ok(Json(json!({
        "filename": filename,
        "path": path.to_string_lossy(),
        "pem": info.cert_pem,
        "fingerprint": info.fingerprint,
        "sans": info.sans,
    })))
}
