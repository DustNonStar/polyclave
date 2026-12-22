//! Stage 3 durable state: 10-minute one-time pairing tickets, paired devices,
//! Agent Mesh nodes, and private notification channels.
use crate::{decode_enum, enum_value, new_id, now, parse_json, Error, Result, Store};
use polyclave_proto::{
    ChangeTopic, ClientKind, MeshNodeDto, MeshNodeStatus, NotificationChannelDto,
    NotificationChannelKind, NotificationFailureDto, PairedDeviceDto, PairingTicketDto,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
};

/// Additive, idempotent Stage 3 schema.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS pairing_tickets (
  id           TEXT PRIMARY KEY,
  ticket_hash  TEXT NOT NULL UNIQUE,
  client_kind  TEXT NOT NULL CHECK (client_kind IN ('desktop', 'web', 'ios', 'android', 'cli')),
  device_label TEXT NOT NULL,
  expires_at   TEXT NOT NULL,
  used_at      TEXT,
  created_at   TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS paired_devices (
  id            TEXT PRIMARY KEY,
  label         TEXT NOT NULL,
  client_kind   TEXT NOT NULL CHECK (client_kind IN ('desktop', 'web', 'ios', 'android', 'cli')),
  peer_identity TEXT,
  token_hash    TEXT NOT NULL UNIQUE,
  last_seen_at  TEXT,
  revoked_at    TEXT,
  created_at    TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS mesh_nodes (
  id                   TEXT PRIMARY KEY,
  name                 TEXT NOT NULL,
  endpoint             TEXT NOT NULL,
  os_family            TEXT NOT NULL,
  allowed_repos_json   TEXT NOT NULL DEFAULT '[]',
  allowed_actions_json TEXT NOT NULL DEFAULT '[]',
  status               TEXT NOT NULL CHECK (status IN ('online', 'offline', 'revoked')),
  last_heartbeat_at    TEXT,
  created_at           TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS notification_channels (
  id         TEXT PRIMARY KEY,
  kind       TEXT NOT NULL CHECK (kind IN ('ntfy', 'unified_push')),
  label      TEXT NOT NULL,
  endpoint   TEXT NOT NULL,
  topic      TEXT NOT NULL,
  enabled    INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  created_at TEXT NOT NULL
);
";

/// The last `change_log.seq` ever assigned, also when the rows are gone.
const JOURNAL_HEAD: &str = "COALESCE((SELECT seq FROM sqlite_sequence WHERE name='change_log'),0)";

/// Per-channel delivery state. `position` is the last `change_log.seq` settled
/// for the channel; `attempts` and `retry_at` belong to the wakeup at
/// `position + 1`. A NULL position means never positioned: the channel predates
/// the columns, or an older binary added it after a rollback. Both start at the
/// journal head.
pub(crate) fn upgrade_notification_progress(db: &Connection) -> Result<()> {
    let present: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('notification_channels') WHERE name='position')",
        [],
        |r| r.get(0),
    )?;
    if !present {
        db.execute_batch(
            "ALTER TABLE notification_channels ADD COLUMN position INTEGER;
             ALTER TABLE notification_channels ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE notification_channels ADD COLUMN retry_at TEXT;",
        )?;
    }
    db.execute_batch(&format!(
        "UPDATE notification_channels SET position={JOURNAL_HEAD} WHERE position IS NULL;"
    ))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS notification_failures (
           channel_id  TEXT NOT NULL,
           seq         INTEGER NOT NULL,
           topic       TEXT NOT NULL,
           entity_id   TEXT NOT NULL,
           error_class TEXT NOT NULL,
           failed_at   TEXT NOT NULL
         );",
    )?;
    Ok(())
}

/// Unclassified tickets and devices keep their existing project access, not
/// the new owner default. Only an invitation can grant a device owner rights.
pub(crate) fn upgrade_device_access(db: &Connection) -> Result<()> {
    for table in ["pairing_tickets", "paired_devices"] {
        let present: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='access_json')",
            [table],
            |row| row.get(0),
        )?;
        if !present {
            db.execute_batch(&format!(
                r#"ALTER TABLE {table} ADD COLUMN access_json TEXT NOT NULL DEFAULT '{{"role":"legacy"}}';"#
            ))?;
        }
    }
    let versioned: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('paired_devices') WHERE name='access_version')",
        [], |r| r.get(0),
    )?;
    if !versioned {
        db.execute_batch(
            "ALTER TABLE paired_devices ADD COLUMN access_version INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// A host-issued capability, independent of the device label, platform and
/// connection. Project IDs name existing Hub sessions, never caller paths.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeviceAccess {
    Owner,
    LocalCli,
    Legacy,
    ReadOnly { project_ids: Vec<String> },
}

impl DeviceAccess {
    fn validate(&self, db: &Connection) -> Result<()> {
        if let Self::ReadOnly { project_ids } = self {
            if project_ids.is_empty() {
                return Err(Error::Invalid("select at least one project"));
            }
            for id in project_ids {
                let registered: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?1 AND role='hub')",
                    [id],
                    |r| r.get(0),
                )?;
                if !registered {
                    return Err(Error::Invalid("unknown project"));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct DeviceAuthorization {
    pub device: PairedDeviceDto,
    pub access: DeviceAccess,
    version: i64,
}

/// A stream guard is shared by live subscriptions for one device only. The
/// single SQLite writer registers guards and invalidates them before it commits
/// a grant change. A failed commit can force a reconnect but never stale access.
#[derive(Clone, Default)]
pub(crate) struct DeviceStreams(Arc<Mutex<HashMap<String, Weak<AtomicBool>>>>);

pub struct DeviceStream(Arc<AtomicBool>);

impl DeviceStream {
    pub fn current(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl DeviceStreams {
    fn subscribe(&self, id: String) -> Result<DeviceStream> {
        let mut streams = self.0.lock().map_err(|_| Error::Closed)?;
        if let Some(active) = streams.get(&id).and_then(Weak::upgrade) {
            return Ok(DeviceStream(active));
        }
        let active = Arc::new(AtomicBool::new(true));
        streams.insert(id, Arc::downgrade(&active));
        Ok(DeviceStream(active))
    }

    fn invalidate(&self, id: &str) -> Result<()> {
        let mut streams = self.0.lock().map_err(|_| Error::Closed)?;
        if let Some(active) = streams.remove(id).and_then(|weak| weak.upgrade()) {
            active.store(false, Ordering::Release);
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct NewMeshNode {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub os_family: String,
    pub allowed_repos: Vec<String>,
    pub allowed_actions: Vec<String>,
    pub status: MeshNodeStatus,
}

/// The node that was probed, not merely its reusable id. Its watermark is
/// private so a response cannot be rebound to a newer configuration.
pub struct MeshNodeProbe {
    node: MeshNodeDto,
    watermark: i64,
}

impl MeshNodeProbe {
    pub fn node(&self) -> &MeshNodeDto {
        &self.node
    }
}

/// An enabled channel and where its delivery stands.
#[derive(Clone, Debug)]
pub struct NotificationDelivery {
    pub channel: NotificationChannelDto,
    pub position: i64,
    pub attempts: u32,
    /// False while a retry is still backing off.
    pub due: bool,
}

#[derive(Clone, Debug)]
pub struct NewNotificationChannel {
    pub id: Option<String>,
    pub kind: NotificationChannelKind,
    pub label: String,
    pub endpoint: String,
    pub topic: String,
    pub enabled: bool,
}

fn hash_secret(secret: &str) -> String {
    let digest = Sha256::digest(secret.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn read_ticket(db: &Connection, id: &str) -> Result<PairingTicketDto> {
    db.query_row(
        "SELECT id, client_kind, device_label, expires_at, used_at, created_at
         FROM pairing_tickets WHERE id=?1",
        [id],
        |r| {
            let kind: String = r.get(1)?;
            Ok(PairingTicketDto {
                id: r.get(0)?,
                client_kind: decode_enum(&kind)?,
                device_label: r.get(2)?,
                expires_at: r.get(3)?,
                used_at: r.get(4)?,
                created_at: r.get(5)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::NotFound)
}

fn read_device(db: &Connection, id: &str) -> Result<PairedDeviceDto> {
    db.query_row(
        "SELECT id, label, client_kind, peer_identity, last_seen_at, revoked_at, created_at
         FROM paired_devices WHERE id=?1",
        [id],
        |r| {
            let kind: String = r.get(2)?;
            Ok(PairedDeviceDto {
                id: r.get(0)?,
                label: r.get(1)?,
                client_kind: decode_enum(&kind)?,
                peer_identity: r.get(3)?,
                last_seen_at: r.get(4)?,
                revoked_at: r.get(5)?,
                created_at: r.get(6)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::NotFound)
}

fn inspect_device_token_row(db: &Connection, token_hash: &str) -> Result<Option<PairedDeviceDto>> {
    db.query_row(
        "SELECT id, label, client_kind, peer_identity, last_seen_at, revoked_at, created_at
         FROM paired_devices WHERE token_hash=?1",
        [token_hash],
        |r| {
            let kind: String = r.get(2)?;
            Ok(PairedDeviceDto {
                id: r.get(0)?,
                label: r.get(1)?,
                client_kind: decode_enum(&kind)?,
                peer_identity: r.get(3)?,
                last_seen_at: r.get(4)?,
                revoked_at: r.get(5)?,
                created_at: r.get(6)?,
            })
        },
    )
    .optional()
    .map_err(Error::from)
}

pub(crate) fn read_mesh_node(db: &Connection, id: &str) -> Result<MeshNodeDto> {
    db.query_row(
        "SELECT id, name, endpoint, os_family, allowed_repos_json, allowed_actions_json,
                status, last_heartbeat_at, created_at
         FROM mesh_nodes WHERE id=?1",
        [id],
        |r| {
            let status: String = r.get(6)?;
            Ok(MeshNodeDto {
                id: r.get(0)?,
                name: r.get(1)?,
                endpoint: r.get(2)?,
                os_family: r.get(3)?,
                allowed_repos: parse_json(r.get(4)?, 4)?,
                allowed_actions: parse_json(r.get(5)?, 5)?,
                status: decode_enum(&status)?,
                last_heartbeat_at: r.get(7)?,
                created_at: r.get(8)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::NotFound)
}

/// Maps the columns `id, kind, label, endpoint, topic, enabled, created_at`.
fn channel_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<NotificationChannelDto> {
    let kind: String = r.get(1)?;
    Ok(NotificationChannelDto {
        id: r.get(0)?,
        kind: decode_enum(&kind)?,
        label: r.get(2)?,
        endpoint: r.get(3)?,
        topic: r.get(4)?,
        enabled: r.get::<_, i64>(5)? != 0,
        created_at: r.get(6)?,
    })
}

fn read_channel(db: &Connection, id: &str) -> Result<NotificationChannelDto> {
    db.query_row(
        "SELECT id, kind, label, endpoint, topic, enabled, created_at
         FROM notification_channels WHERE id=?1",
        [id],
        channel_from_row,
    )
    .optional()?
    .ok_or(Error::NotFound)
}

impl Store {
    pub fn issue_local_cli_device_token(&self, label: &str) -> Result<(PairedDeviceDto, String)> {
        let (_, secret) =
            self.issue_pairing_ticket(ClientKind::Cli, label, 60, DeviceAccess::LocalCli)?;
        self.exchange_pairing_ticket(&secret, None)
    }

    /// Creates a single-use pairing ticket valid for `ttl_secs` (clamped 60..=600)
    /// and returns `(dto, one_time_plaintext_secret)`. Only the SHA-256 hash is stored.
    pub fn create_pairing_ticket(
        &self,
        client_kind: ClientKind,
        device_label: impl Into<String>,
        ttl_secs: i64,
    ) -> Result<(PairingTicketDto, String)> {
        self.issue_pairing_ticket(client_kind, device_label, ttl_secs, DeviceAccess::Legacy)
    }

    pub fn create_device_invite(
        &self,
        client_kind: ClientKind,
        device_label: String,
        ttl_secs: i64,
        access: DeviceAccess,
    ) -> Result<(PairingTicketDto, String)> {
        if !matches!(access, DeviceAccess::Owner | DeviceAccess::ReadOnly { .. }) {
            return Err(Error::Invalid("unsupported pairing role"));
        }
        self.issue_pairing_ticket(client_kind, device_label, ttl_secs, access)
    }

    fn issue_pairing_ticket(
        &self,
        client_kind: ClientKind,
        device_label: impl Into<String>,
        ttl_secs: i64,
        access: DeviceAccess,
    ) -> Result<(PairingTicketDto, String)> {
        let label = device_label.into();
        if label.trim().is_empty() {
            return Err(Error::Invalid("device_label must not be empty"));
        }
        let ttl = ttl_secs.clamp(60, 600);
        let secret = uuid::Uuid::new_v4().simple().to_string();
        let ticket_hash = hash_secret(&secret);
        let id = new_id('p');
        let kind_str = enum_value(client_kind)?;
        let dto = self.write(move |db| {
            let ts = now(db)?;
            access.validate(db)?;
            let expires: String = db.query_row(
                "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)",
                [format!("+{ttl} seconds")],
                |r| r.get(0),
            )?;
            db.execute(
                "INSERT INTO pairing_tickets (id, ticket_hash, client_kind, device_label, expires_at, created_at, access_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, ticket_hash, kind_str, label.trim(), expires, ts, serde_json::to_string(&access)?],
            )?;
            read_ticket(db, &id)
        })?;
        Ok((dto, secret))
    }

    pub fn list_pairing_tickets(&self) -> Result<Vec<PairingTicketDto>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT id, client_kind, device_label, expires_at, used_at, created_at
                 FROM pairing_tickets ORDER BY rowid DESC LIMIT 50",
            )?;
            let rows = stmt.query_map([], |r| {
                let kind: String = r.get(1)?;
                Ok(PairingTicketDto {
                    id: r.get(0)?,
                    client_kind: decode_enum(&kind)?,
                    device_label: r.get(2)?,
                    expires_at: r.get(3)?,
                    used_at: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::from)
        })
    }

    /// Exchanges a valid, unused, unexpired pairing ticket for a long-lived
    /// device bearer token (returned once; only its SHA-256 hash is persisted).
    pub fn exchange_pairing_ticket(
        &self,
        ticket_secret: &str,
        peer_identity: Option<String>,
    ) -> Result<(PairedDeviceDto, String)> {
        if ticket_secret.trim().is_empty() {
            return Err(Error::Invalid("ticket secret required"));
        }
        let ticket_hash = hash_secret(ticket_secret.trim());
        let raw_token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let token_hash = hash_secret(&raw_token);
        let device_id = new_id('d');
        let dto = self.write(move |db| {
            let ts = now(db)?;
            let row: Option<(String, String, String, String, Option<String>)> = db
                .query_row(
                    "SELECT id, client_kind, device_label, expires_at, used_at
                     FROM pairing_tickets WHERE ticket_hash=?1",
                    [&ticket_hash],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;
            let Some((ticket_id, kind_str, label, expires_at, used_at)) = row else {
                return Err(Error::NotFound);
            };
            if used_at.is_some() || expires_at <= ts {
                return Err(Error::ConflictError);
            }
            let updated = db.execute(
                "UPDATE pairing_tickets SET used_at=?1 WHERE id=?2 AND used_at IS NULL",
                params![ts, ticket_id],
            )?;
            if updated != 1 {
                return Err(Error::ConflictError);
            }
            let peer = peer_identity
                .map(|p| p.trim().to_owned())
                .filter(|p| !p.is_empty());
            let access: DeviceAccess = db.query_row(
                "SELECT access_json FROM pairing_tickets WHERE id=?1",
                [&ticket_id],
                |r| parse_json(r.get(0)?, 0),
            )?;
            access.validate(db)?;
            if access == DeviceAccess::LocalCli && peer.is_some() {
                return Err(Error::ConflictError);
            }
            db.execute(
                "INSERT INTO paired_devices (id, label, client_kind, peer_identity, token_hash, last_seen_at, created_at, access_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
                params![device_id, label, kind_str, peer, token_hash, ts, serde_json::to_string(&access)?],
            )?;
            let dto = read_device(db, &device_id)?;
            Store::append_change(
                db,
                ChangeTopic::Device,
                &dto.id,
                &serde_json::to_value(&dto)?,
            )?;
            Ok(dto)
        })?;
        Ok((dto, raw_token))
    }

    /// Look up a paired device by its bearer token without modifying `last_seen_at`
    /// or hiding revoked devices.
    pub fn inspect_device_token(&self, token: &str) -> Result<Option<PairedDeviceDto>> {
        let token_hash = hash_secret(token);
        self.read(move |db| inspect_device_token_row(db, &token_hash))
    }

    /// Read-only token lookup on an existing SQLite database file without
    /// creating directories, migrating schema, or updating `last_seen_at`.
    pub fn inspect_device_token_at(
        path: impl AsRef<Path>,
        token: &str,
    ) -> Result<Option<PairedDeviceDto>> {
        let path = path.as_ref();
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Err(Error::Invalid("device store must be a regular file")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::InvalidDetail(e.to_string())),
        }
        let db = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let token_hash = hash_secret(token);
        inspect_device_token_row(&db, &token_hash)
    }

    /// Verifies a device bearer token against the peer identity the device was
    /// paired with.
    ///
    /// The two must agree exactly, in both directions: a remote call that names
    /// `Tailscale-User-Login` is accepted only for a device whose persisted
    /// `peer_identity` is that same value, so a device paired locally (no
    /// binding) can never pass a remote Tailscale check, and a bound device
    /// cannot be used without its identity. Revoked tokens never pass.
    pub fn verify_device_token(
        &self,
        token: &str,
        peer_identity: Option<&str>,
    ) -> Result<Option<PairedDeviceDto>> {
        Ok(self
            .authenticate_device(token, peer_identity)?
            .map(|auth| auth.device))
    }

    /// Resolve the current grant in the same transaction as the identity check.
    pub fn authenticate_device(
        &self,
        token: &str,
        peer_identity: Option<&str>,
    ) -> Result<Option<DeviceAuthorization>> {
        let token_hash = hash_secret(token);
        let peer_owned = peer_identity.map(str::to_owned);
        self.write(move |db| {
            let row: Option<(String, Option<String>, Option<String>)> = db
                .query_row(
                    "SELECT id, peer_identity, revoked_at FROM paired_devices WHERE token_hash=?1",
                    [&token_hash],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((id, expected_peer, revoked_at)) = row else {
                return Ok(None);
            };
            if revoked_at.is_some() {
                return Ok(None);
            }
            if peer_owned.as_deref() != expected_peer.as_deref() {
                return Ok(None);
            }
            let ts = now(db)?;
            db.execute(
                "UPDATE paired_devices SET last_seen_at=?1 WHERE id=?2",
                params![ts, id],
            )?;
            let (access, version) = db.query_row(
                "SELECT access_json, access_version FROM paired_devices WHERE id=?1",
                [&id],
                |r| Ok((parse_json(r.get(0)?, 0)?, r.get(1)?)),
            )?;
            Ok(Some(DeviceAuthorization {
                device: read_device(db, &id)?,
                access,
                version,
            }))
        })
    }

    /// Register only after subscribing to the daemon broadcast. The durable
    /// check and registration are serialized with all grant changes.
    pub fn subscribe_device_stream(
        &self,
        auth: DeviceAuthorization,
    ) -> Result<Option<DeviceStream>> {
        let streams = self.device_streams();
        self.write(move |db| {
            let active: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM paired_devices WHERE id=?1 AND peer_identity IS ?2
                 AND revoked_at IS NULL AND access_version=?3 AND access_json=?4)",
                params![
                    auth.device.id,
                    auth.device.peer_identity,
                    auth.version,
                    serde_json::to_string(&auth.access)?
                ],
                |r| r.get(0),
            )?;
            if !active || matches!(auth.access, DeviceAccess::ReadOnly { .. }) {
                return Ok(None);
            }
            streams.subscribe(auth.device.id).map(Some)
        })
    }

    /// Trusted host operation: reduce to read-only without ever widening a
    /// previously scoped grant. No role change is accepted from a device.
    pub fn restrict_paired_device(&self, id: &str, project_ids: Vec<String>) -> Result<()> {
        let id = id.to_owned();
        let streams = self.device_streams();
        self.write(move |db| {
            let old: DeviceAccess = db.query_row(
                "SELECT access_json FROM paired_devices WHERE id=?1 AND revoked_at IS NULL",
                [&id], |r| parse_json(r.get(0)?, 0)
            ).optional()?.ok_or(Error::NotFound)?;
            if let DeviceAccess::ReadOnly { project_ids: allowed } = old {
                if !project_ids.iter().all(|project| allowed.contains(project)) {
                    return Err(Error::ConflictError);
                }
            }
            let access = DeviceAccess::ReadOnly { project_ids };
            access.validate(db)?;
            db.execute(
                "UPDATE paired_devices SET access_json=?2, access_version=access_version+1 WHERE id=?1",
                params![id, serde_json::to_string(&access)?],
            )?;
            streams.invalidate(&id)
        })
    }

    pub fn list_paired_devices(&self) -> Result<Vec<PairedDeviceDto>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT id, label, client_kind, peer_identity, last_seen_at, revoked_at, created_at
                 FROM paired_devices ORDER BY rowid DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                let kind: String = r.get(2)?;
                Ok(PairedDeviceDto {
                    id: r.get(0)?,
                    label: r.get(1)?,
                    client_kind: decode_enum(&kind)?,
                    peer_identity: r.get(3)?,
                    last_seen_at: r.get(4)?,
                    revoked_at: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::from)
        })
    }

    pub fn revoke_paired_device(&self, id: &str) -> Result<PairedDeviceDto> {
        let id = id.to_owned();
        let streams = self.device_streams();
        self.write(move |db| {
            let ts = now(db)?;
            let changed = db.execute(
                "UPDATE paired_devices SET revoked_at=COALESCE(revoked_at, ?1),
                 access_version=access_version+(revoked_at IS NULL) WHERE id=?2",
                params![ts, id],
            )?;
            if changed == 0 {
                return Err(Error::NotFound);
            }
            let dto = read_device(db, &id)?;
            Store::append_change(
                db,
                ChangeTopic::Device,
                &dto.id,
                &serde_json::to_value(&dto)?,
            )?;
            streams.invalidate(&id)?;
            Ok(dto)
        })
    }

    pub fn upsert_mesh_node(&self, input: NewMeshNode) -> Result<MeshNodeDto> {
        if input.id.trim().is_empty() || input.name.trim().is_empty() {
            return Err(Error::Invalid("mesh node id and name are required"));
        }
        let repos_json = serde_json::to_string(&input.allowed_repos)?;
        let actions_json = serde_json::to_string(&input.allowed_actions)?;
        let status_str = enum_value(input.status)?;
        self.write(move |db| {
            let ts = now(db)?;
            let changed = db.execute(
                "INSERT INTO mesh_nodes (id, name, endpoint, os_family, allowed_repos_json, allowed_actions_json, status, last_heartbeat_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                   name=excluded.name,
                   endpoint=excluded.endpoint,
                   os_family=excluded.os_family,
                   allowed_repos_json=excluded.allowed_repos_json,
                   allowed_actions_json=excluded.allowed_actions_json,
                   status=excluded.status,
                   last_heartbeat_at=excluded.last_heartbeat_at
                 WHERE mesh_nodes.status!='revoked'",
                params![
                    input.id,
                    input.name,
                    input.endpoint,
                    input.os_family,
                    repos_json,
                    actions_json,
                    status_str,
                    ts
                ],
            )?;
            // An ordinary save, including a stale background save, is not a
            // trusted re-enrollment. Keep revoked identities tombstoned.
            if changed == 0 {
                return Err(Error::ConflictError);
            }
            let dto = read_mesh_node(db, &input.id)?;
            Store::append_change(
                db,
                ChangeTopic::MeshNode,
                &dto.id,
                &serde_json::to_value(&dto)?,
            )?;
            Ok(dto)
        })
    }

    pub fn list_mesh_nodes(&self) -> Result<Vec<MeshNodeDto>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT id, name, endpoint, os_family, allowed_repos_json, allowed_actions_json,
                        status, last_heartbeat_at, created_at
                 FROM mesh_nodes ORDER BY rowid DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                let status: String = r.get(6)?;
                Ok(MeshNodeDto {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    endpoint: r.get(2)?,
                    os_family: r.get(3)?,
                    allowed_repos: parse_json(r.get(4)?, 4)?,
                    allowed_actions: parse_json(r.get(5)?, 5)?,
                    status: decode_enum(&status)?,
                    last_heartbeat_at: r.get(7)?,
                    created_at: r.get(8)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::from)
        })
    }

    pub fn get_mesh_node(&self, id: &str) -> Result<MeshNodeDto> {
        let id = id.to_owned();
        self.read(move |db| read_mesh_node(db, &id))
    }

    pub fn mesh_probe_targets(&self) -> Result<Vec<MeshNodeProbe>> {
        // Take the watermark first: any same-node write between the two
        // reads invalidates this observation too, never the reverse.
        let watermark = self.read(|db| {
            Ok(db.query_row(
                "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='change_log'), 0)",
                [],
                |r| r.get(0),
            )?)
        })?;
        Ok(self
            .list_mesh_nodes()?
            .into_iter()
            .filter(|node| node.status != MeshNodeStatus::Revoked)
            .map(|node| MeshNodeProbe { node, watermark })
            .collect())
    }

    pub fn update_mesh_node_status(
        &self,
        probe: MeshNodeProbe,
        alive: bool,
    ) -> Result<MeshNodeDto> {
        let status = if alive {
            MeshNodeStatus::Online
        } else {
            MeshNodeStatus::Offline
        };
        let status_str = enum_value(status)?;
        self.write(move |db| {
            let id = &probe.node.id;
            let existing = read_mesh_node(db, id)?;
            if existing.status == MeshNodeStatus::Revoked || existing != probe.node {
                return Err(Error::ConflictError);
            }
            // Every configuration, revocation and health write emits a mesh
            // change in the same transaction. Reject ABA even if timestamps
            // coincide, and discard the observation if evidence rolled off.
            let current: bool = db.query_row(
                "SELECT COUNT(*) = (SELECT seq FROM sqlite_sequence WHERE name='change_log') - ?1
                    AND COUNT(*) FILTER (WHERE topic='mesh_node' AND entity_id=?2) = 0
                 FROM change_log WHERE seq > ?1",
                params![probe.watermark, id],
                |row| row.get(0),
            )?;
            if !current {
                return Err(Error::ConflictError);
            }
            let ts = now(db)?;
            if status == MeshNodeStatus::Online {
                db.execute(
                    "UPDATE mesh_nodes SET status=?1, last_heartbeat_at=?2 WHERE id=?3 AND status!='revoked'",
                    params![status_str, ts, id],
                )?;
            } else {
                db.execute(
                    "UPDATE mesh_nodes SET status=?1 WHERE id=?2 AND status!='revoked'",
                    params![status_str, id],
                )?;
            }
            let dto = read_mesh_node(db, id)?;
            Store::append_change(
                db,
                ChangeTopic::MeshNode,
                &dto.id,
                &serde_json::to_value(&dto)?,
            )?;
            Ok(dto)
        })
    }

    pub fn revoke_mesh_node(&self, id: &str) -> Result<MeshNodeDto> {
        let id = id.to_owned();
        self.write(move |db| {
            let changed = db.execute(
                "UPDATE mesh_nodes SET status='revoked', allowed_repos_json='[]', allowed_actions_json='[]' WHERE id=?1",
                [&id],
            )?;
            if changed == 0 {
                return Err(Error::NotFound);
            }
            let dto = read_mesh_node(db, &id)?;
            Store::append_change(
                db,
                ChangeTopic::MeshNode,
                &dto.id,
                &serde_json::to_value(&dto)?,
            )?;
            Ok(dto)
        })
    }

    pub fn upsert_notification_channel(
        &self,
        input: NewNotificationChannel,
    ) -> Result<NotificationChannelDto> {
        if input.label.trim().is_empty()
            || input.endpoint.trim().is_empty()
            || input.topic.trim().is_empty()
        {
            return Err(Error::Invalid(
                "channel label, endpoint, and topic are required",
            ));
        }
        let id = input.id.unwrap_or_else(|| new_id('n'));
        let kind_str = enum_value(input.kind)?;
        let enabled = i64::from(input.enabled);
        self.write(move |db| {
            let ts = now(db)?;
            // A new channel, or one being enabled again, starts at the journal
            // head so that it is not flooded with what happened before. Retry
            // state belongs to the target, so a new target starts afresh.
            db.execute(
                "INSERT INTO notification_channels (id, kind, label, endpoint, topic, enabled, created_at, position)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL)
                 ON CONFLICT(id) DO UPDATE SET
                   position=CASE WHEN notification_channels.enabled=0 AND excluded.enabled=1
                     THEN excluded.position ELSE notification_channels.position END,
                   attempts=CASE WHEN (notification_channels.enabled=0 AND excluded.enabled=1)
                     OR notification_channels.kind!=excluded.kind
                     OR notification_channels.endpoint!=excluded.endpoint
                     OR notification_channels.topic!=excluded.topic
                     THEN 0 ELSE notification_channels.attempts END,
                   retry_at=CASE WHEN (notification_channels.enabled=0 AND excluded.enabled=1)
                     OR notification_channels.kind!=excluded.kind
                     OR notification_channels.endpoint!=excluded.endpoint
                     OR notification_channels.topic!=excluded.topic
                     THEN NULL ELSE notification_channels.retry_at END,
                   kind=excluded.kind,
                   label=excluded.label,
                   endpoint=excluded.endpoint,
                   topic=excluded.topic,
                   enabled=excluded.enabled",
                params![id, kind_str, input.label, input.endpoint, input.topic, enabled, ts],
            )?;
            let dto = read_channel(db, &id)?;
            let seq = Store::append_change(
                db,
                ChangeTopic::Notification,
                &dto.id,
                &serde_json::to_value(&dto)?,
            )?;
            // A new or re-enabled channel starts after this change.
            db.execute(
                "UPDATE notification_channels SET position=?2 WHERE id=?1 AND position IS NULL",
                params![dto.id, seq],
            )?;
            Ok(dto)
        })
    }

    pub fn list_notification_channels(&self) -> Result<Vec<NotificationChannelDto>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT id, kind, label, endpoint, topic, enabled, created_at
                 FROM notification_channels ORDER BY rowid DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                let kind: String = r.get(1)?;
                Ok(NotificationChannelDto {
                    id: r.get(0)?,
                    kind: decode_enum(&kind)?,
                    label: r.get(2)?,
                    endpoint: r.get(3)?,
                    topic: r.get(4)?,
                    enabled: r.get::<_, i64>(5)? != 0,
                    created_at: r.get(6)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::from)
        })
    }

    pub fn delete_notification_channel(&self, id: &str) -> Result<()> {
        let id = id.to_owned();
        self.write(move |db| {
            let deleted = db.execute("DELETE FROM notification_channels WHERE id=?1", [&id])?;
            if deleted == 0 {
                return Err(Error::NotFound);
            }
            db.execute(
                "DELETE FROM notification_failures WHERE channel_id=?1",
                [&id],
            )?;
            Store::append_change(
                db,
                ChangeTopic::Notification,
                &id,
                &serde_json::json!({"id": id, "deleted": true}),
            )?;
            Ok(())
        })
    }

    /// `None` when the channel was disabled or removed. One query, so the
    /// channel and its progress are from the same moment.
    pub fn notification_delivery(&self, id: &str) -> Result<Option<NotificationDelivery>> {
        self.read(|db| {
            db.query_row(
                "SELECT id, kind, label, endpoint, topic, enabled, created_at, position, attempts,
                        retry_at IS NULL OR retry_at <= strftime('%Y-%m-%dT%H:%M:%fZ','now')
                 FROM notification_channels
                 WHERE id=?1 AND enabled=1 AND position IS NOT NULL",
                [id],
                |r| {
                    Ok(NotificationDelivery {
                        channel: channel_from_row(r)?,
                        position: r.get(7)?,
                        attempts: r.get(8)?,
                        due: r.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(Error::from)
        })
    }

    // The writers below apply only while the channel is enabled, still at `from`
    // and still has the target of `channel`, so a send in flight cannot undo a
    // disable or re-enable, or count against a new target.

    /// Settles everything up to `to` and clears the retry state.
    pub fn advance_notification(
        &self,
        channel: &NotificationChannelDto,
        from: i64,
        to: i64,
    ) -> Result<bool> {
        let (channel, kind) = (channel.clone(), enum_value(channel.kind)?);
        self.write(move |db| {
            Ok(db.execute(
                "UPDATE notification_channels SET position=?3, attempts=0, retry_at=NULL
                 WHERE id=?1 AND enabled=1 AND position=?2
                   AND kind=?4 AND endpoint=?5 AND topic=?6",
                params![channel.id, from, to, kind, channel.endpoint, channel.topic],
            )? == 1)
        })
    }

    /// Settles up to `to` and holds the next wakeup back for `delay_secs`.
    pub fn delay_notification(
        &self,
        channel: &NotificationChannelDto,
        from: i64,
        to: i64,
        attempts: u32,
        delay_secs: u64,
    ) -> Result<bool> {
        let (channel, kind) = (channel.clone(), enum_value(channel.kind)?);
        self.write(move |db| {
            Ok(db.execute(
                "UPDATE notification_channels SET position=?3, attempts=?4,
                        retry_at=strftime('%Y-%m-%dT%H:%M:%fZ','now',?5)
                 WHERE id=?1 AND enabled=1 AND position=?2
                   AND kind=?6 AND endpoint=?7 AND topic=?8",
                params![
                    channel.id,
                    from,
                    to,
                    attempts,
                    format!("+{delay_secs} seconds"),
                    kind,
                    channel.endpoint,
                    channel.topic
                ],
            )? == 1)
        })
    }

    /// Records the wakeup at `seq` as given up and moves past it.
    pub fn fail_notification(
        &self,
        channel: &NotificationChannelDto,
        from: i64,
        seq: i64,
        topic: &str,
        entity_id: &str,
        error_class: &'static str,
    ) -> Result<bool> {
        let (channel, kind) = (channel.clone(), enum_value(channel.kind)?);
        let (topic, entity_id) = (topic.to_owned(), entity_id.to_owned());
        self.write(move |db| {
            let moved = db.execute(
                "UPDATE notification_channels SET position=?3, attempts=0, retry_at=NULL
                 WHERE id=?1 AND enabled=1 AND position=?2
                   AND kind=?4 AND endpoint=?5 AND topic=?6",
                params![channel.id, from, seq, kind, channel.endpoint, channel.topic],
            )? == 1;
            if moved {
                db.execute(
                    "INSERT INTO notification_failures VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![channel.id, seq, topic, entity_id, error_class, now(db)?],
                )?;
            }
            Ok(moved)
        })
    }

    /// If the journal no longer reaches back to `from`, records the gap and
    /// returns the position from which what is left can be read.
    pub fn record_notification_gap(&self, id: &str, from: i64) -> Result<Option<i64>> {
        let id = id.to_owned();
        self.write(move |db| {
            let (min, head): (Option<i64>, i64) = db.query_row(
                &format!("SELECT MIN(seq), {JOURNAL_HEAD} FROM change_log"),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let to = match min {
                _ if from > head => head,
                Some(min) if from < min - 1 => min - 1,
                // Emptied journal: the next event is `head + 1`.
                None if from < head => head,
                _ => return Ok(None),
            };
            let moved = db.execute(
                "UPDATE notification_channels SET position=?3, attempts=0, retry_at=NULL
                 WHERE id=?1 AND enabled=1 AND position=?2",
                params![id, from, to],
            )? == 1;
            if !moved {
                return Ok(None);
            }
            db.execute(
                "INSERT INTO notification_failures VALUES (?1, ?2, 'journal', '', 'journal_gap', ?3)",
                params![id, from, now(db)?],
            )?;
            Ok(Some(to))
        })
    }

    /// The newest given-up wakeups and gaps of one channel.
    pub fn notification_failures(&self, id: &str) -> Result<Vec<NotificationFailureDto>> {
        self.read(|db| {
            let mut stmt = db.prepare(
                "SELECT seq, topic, entity_id, error_class, failed_at
                 FROM notification_failures WHERE channel_id=?1 ORDER BY rowid DESC LIMIT 20",
            )?;
            let rows = stmt.query_map([id], |r| {
                Ok(NotificationFailureDto {
                    seq: r.get(0)?,
                    topic: r.get(1)?,
                    entity_id: r.get(2)?,
                    error_class: r.get(3)?,
                    failed_at: r.get(4)?,
                })
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::from)
        })
    }
}

#[cfg(test)]
mod device_access_tests {
    use super::*;

    #[test]
    fn device_grant_versions_stop_active_and_pending_subscriptions() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("db")).unwrap();
        let (hub, _) = store.project_hub("fixture", "fixture").unwrap();
        let (other, _) = store.project_hub("other", "other").unwrap();
        let (_, secret) = store
            .create_device_invite(ClientKind::Web, "test".into(), 60, DeviceAccess::Owner)
            .unwrap();
        let (device, token) = store.exchange_pairing_ticket(&secret, None).unwrap();
        let auth = store.authenticate_device(&token, None).unwrap().unwrap();
        let live = store
            .subscribe_device_stream(auth.clone())
            .unwrap()
            .unwrap();
        assert!(live.current());
        store
            .restrict_paired_device(&device.id, vec![hub.clone()])
            .unwrap();
        assert!(!live.current());
        assert!(store.subscribe_device_stream(auth).unwrap().is_none());
        assert!(matches!(
            store.restrict_paired_device(&device.id, vec![other]),
            Err(Error::ConflictError)
        ));
        let restricted = store.authenticate_device(&token, None).unwrap().unwrap();
        assert_eq!(restricted.version, 1);
        assert_eq!(
            restricted.access,
            DeviceAccess::ReadOnly {
                project_ids: vec![hub]
            }
        );
        assert!(store.subscribe_device_stream(restricted).unwrap().is_none());
    }

    #[test]
    fn legacy_grants_do_not_inherit_owner_and_scoped_invites_survive_restart() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute_batch(
            "INSERT INTO paired_devices(id,label,client_kind,token_hash,created_at)
             VALUES ('old','old','cli','fixture','now');
             INSERT INTO pairing_tickets(id,ticket_hash,client_kind,device_label,expires_at,created_at)
             VALUES ('invite','fixture','ios','old','later','now');",
        )
        .unwrap();
        upgrade_device_access(&db).unwrap();
        upgrade_device_access(&db).unwrap();
        for table in ["paired_devices", "pairing_tickets"] {
            let access: DeviceAccess = db
                .query_row(&format!("SELECT access_json FROM {table}"), [], |r| {
                    parse_json(r.get(0)?, 0)
                })
                .unwrap();
            assert_eq!(access, DeviceAccess::Legacy);
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let store = Store::open(&path).unwrap();
        let (hub, _) = store.project_hub("fixture", "fixture").unwrap();
        let grant = DeviceAccess::ReadOnly {
            project_ids: vec![hub],
        };
        let (_, secret) = store
            .create_device_invite(ClientKind::Cli, "reader".into(), 60, grant.clone())
            .unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let (_, token) = store.exchange_pairing_ticket(&secret, None).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store
                .authenticate_device(&token, None)
                .unwrap()
                .unwrap()
                .access,
            grant
        );
    }
}
