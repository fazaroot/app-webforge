-- v0.6.0: HTTPS lokal per server (terminasi TLS rustls di core sebagai
-- reverse proxy di depan backend HTTP engine, sertifikat self-signed
-- per server) dan edit document root server existing (pending saat
-- server berjalan, berlaku pada start/restart berikutnya).
ALTER TABLE server_instances ADD COLUMN https_enabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE server_instances ADD COLUMN https_port INTEGER;
-- 'off' | 'running' | 'error' — status proxy HTTPS nyata terakhir.
ALTER TABLE server_instances ADD COLUMN https_status TEXT NOT NULL DEFAULT 'off';
ALTER TABLE server_instances ADD COLUMN https_error TEXT;
ALTER TABLE server_instances ADD COLUMN https_cert_fingerprint TEXT;
ALTER TABLE server_instances ADD COLUMN https_cert_sans TEXT;
ALTER TABLE server_instances ADD COLUMN https_cert_created_at TEXT;
ALTER TABLE server_instances ADD COLUMN pending_document_root TEXT;
