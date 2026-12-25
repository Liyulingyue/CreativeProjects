use crate::error::{AppError, AppResult};
use parking_lot::Mutex;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_FULL_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::from_millis(20_000))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;",
        )?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

        pub fn call_sync<T, F>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<T>,
    {
        let guard = self.conn.lock();
        f(&guard).map_err(AppError::from)
    }

    }

pub fn init_schema(app: &Db, search: &Db, index: &Db) -> AppResult<()> {
    app.call_sync(|conn| {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY,
                username TEXT NOT NULL UNIQUE,
                password_hash TEXT NOT NULL,
                salt TEXT NOT NULL,
                role TEXT NOT NULL DEFAULT 'user',
                disabled INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS restrictions (
                path TEXT NOT NULL,
                user_id TEXT NOT NULL,
                restriction TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                PRIMARY KEY (path, user_id)
            );

            CREATE TABLE IF NOT EXISTS tokens (
                token TEXT PRIMARY KEY,
                username TEXT NOT NULL,
                expires REAL NOT NULL,
                created_at REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_tokens_user ON tokens(username);

            -- How many times in a row a name got the password wrong, and
            -- until when it is locked out.
            CREATE TABLE IF NOT EXISTS login_attempts (
                username TEXT PRIMARY KEY,
                failures INTEGER NOT NULL DEFAULT 0,
                locked_until REAL NOT NULL DEFAULT 0,
                updated_at REAL NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS api_tokens (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                username TEXT NOT NULL,
                name TEXT NOT NULL DEFAULT '',
                prefix TEXT NOT NULL,
                token_hash TEXT NOT NULL UNIQUE,
                scopes TEXT NOT NULL DEFAULT '["read"]',
                created_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL DEFAULT 0,
                last_used_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_api_tokens_user ON api_tokens(user_id);
            CREATE INDEX IF NOT EXISTS idx_api_tokens_hash ON api_tokens(token_hash);

            CREATE TABLE IF NOT EXISTS shares (
                id TEXT PRIMARY KEY,
                path TEXT NOT NULL,
                is_dir INTEGER NOT NULL DEFAULT 0,
                size INTEGER NOT NULL DEFAULT 0,
                name TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL DEFAULT 0,
                password_hash TEXT,
                max_downloads INTEGER NOT NULL DEFAULT 0,
                downloads INTEGER NOT NULL DEFAULT 0,
                last_access INTEGER NOT NULL DEFAULT 0,
                revoked INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS versions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                path TEXT NOT NULL,
                blob TEXT NOT NULL,
                size INTEGER NOT NULL,
                created_at INTEGER NOT NULL,
                note TEXT DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_versions_path ON versions(path, created_at DESC);

            CREATE TABLE IF NOT EXISTS favorites (
                path TEXT NOT NULL,
                user_id TEXT NOT NULL,
                name TEXT DEFAULT '',
                is_dir INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                PRIMARY KEY (path, user_id)
            );
            CREATE INDEX IF NOT EXISTS idx_favorites_user ON favorites(user_id, created_at DESC);

            CREATE TABLE IF NOT EXISTS upload_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                at REAL NOT NULL,
                user_id TEXT NOT NULL DEFAULT '',
                username TEXT NOT NULL DEFAULT '',
                path TEXT NOT NULL,
                name TEXT NOT NULL DEFAULT '',
                size INTEGER NOT NULL DEFAULT 0,
                rel_dir TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS llm_providers (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                base_url TEXT NOT NULL,
                model TEXT NOT NULL,
                api_key TEXT DEFAULT '',
                is_main INTEGER DEFAULT 0,
                max_tokens INTEGER,
                reasoning_budget INTEGER NOT NULL DEFAULT 1024,
                created_at INTEGER,
                updated_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS embedding_providers (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                base_url TEXT NOT NULL,
                model TEXT NOT NULL,
                dim TEXT DEFAULT 'AUTO',
                api_key TEXT DEFAULT '',
                is_index INTEGER DEFAULT 0,
                is_search INTEGER DEFAULT 0,
                created_at INTEGER,
                updated_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS service_endpoints (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                ocr_base_url TEXT NOT NULL DEFAULT '',
                ocr_api_key TEXT NOT NULL DEFAULT '',
                image_embedding_base_url TEXT NOT NULL DEFAULT ''
            );

            INSERT OR IGNORE INTO service_endpoints (id) VALUES (1);

            CREATE TABLE IF NOT EXISTS chat_sessions (
                id TEXT PRIMARY KEY,
                title TEXT DEFAULT '',
                session_type TEXT DEFAULT 'chat',
                updated_at INTEGER,
                provider_id TEXT,
                owner TEXT DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS chat_messages (
                id TEXT PRIMARY KEY,
                session_id TEXT,
                role TEXT,
                content TEXT,
                reasoning TEXT DEFAULT '',
                activity TEXT DEFAULT '[]',
                sources TEXT,
                timestamp INTEGER,
                ttft_ms INTEGER DEFAULT 0,
                total_ms INTEGER DEFAULT 0,
                tokens INTEGER DEFAULT 0,
                tps REAL DEFAULT 0.0,
                use_fast INTEGER DEFAULT 0,
                provider_id TEXT,
                plans TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_messages_session ON chat_messages(session_id);

            CREATE TABLE IF NOT EXISTS plans (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL DEFAULT '',
                summary TEXT NOT NULL DEFAULT '',
                actions TEXT NOT NULL DEFAULT '[]',
                status TEXT NOT NULL DEFAULT 'pending',
                source TEXT NOT NULL DEFAULT '',
                owner TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                decided_at INTEGER,
                executed_at INTEGER,
                error TEXT
            );

            CREATE TABLE IF NOT EXISTS execution_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                plan_id TEXT NOT NULL,
                action_index INTEGER NOT NULL DEFAULT 0,
                action_type TEXT NOT NULL DEFAULT '',
                ok INTEGER NOT NULL DEFAULT 0,
                message TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS digests (
                date TEXT PRIMARY KEY,
                content TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                files_count INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS ocr_text (
                path TEXT PRIMARY KEY,
                mtime REAL NOT NULL,
                size INTEGER NOT NULL,
                pages INTEGER NOT NULL DEFAULT 0,
                chars INTEGER NOT NULL DEFAULT 0,
                text TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL DEFAULT 'done',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ocr_pages (
                path TEXT NOT NULL,
                page_no INTEGER NOT NULL,
                text TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (path, page_no)
            );

            CREATE TABLE IF NOT EXISTS trash_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts INTEGER NOT NULL,
                entry_id TEXT NOT NULL,
                name TEXT NOT NULL DEFAULT '',
                rel_path TEXT NOT NULL DEFAULT '',
                size INTEGER NOT NULL DEFAULT 0,
                reason TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS file_vectors (
                id TEXT PRIMARY KEY,
                file_path TEXT NOT NULL,
                chunk_idx INTEGER NOT NULL,
                content TEXT NOT NULL,
                vector BLOB NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_file_vectors_path ON file_vectors(file_path);

            CREATE TABLE IF NOT EXISTS image_vectors (
                id TEXT PRIMARY KEY,
                file_path TEXT NOT NULL UNIQUE,
                content_hash TEXT NOT NULL DEFAULT '',
                vector BLOB NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS snapshots (
                date TEXT PRIMARY KEY,
                root_path TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                truncated INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS snapshot_files (
                date TEXT NOT NULL,
                path TEXT NOT NULL,
                is_dir INTEGER NOT NULL DEFAULT 0,
                size INTEGER NOT NULL DEFAULT 0,
                modified REAL NOT NULL DEFAULT 0,
                PRIMARY KEY (date, path)
            );

            CREATE TABLE IF NOT EXISTS image_index_status (
                path TEXT PRIMARY KEY,
                content_hash TEXT NOT NULL,
                indexed_at INTEGER NOT NULL
            );

            -- What a key may do at a path.
            --
            -- A key is a delegation of the account it belongs to, and
            -- a delegation can be narrower than the account.  The
            -- rules live with the key rather than with the folder,
            -- because the number of keys is small and stable while the
            -- number of folders grows: a new private folder costs one
            -- rule per key, not one rule per folder.
            --
            -- The subject says whose rule it is: the id of a key, or
            -- "*" for every key.  A rule of every key is how a folder
            -- that nobody may see is expressed once instead of once
            -- per key, and a key may still override it by having a
            -- rule of its own at the same path.
            CREATE TABLE IF NOT EXISTS token_acl (
                id TEXT PRIMARY KEY,
                subject TEXT NOT NULL,
                path TEXT NOT NULL,
                mode TEXT NOT NULL DEFAULT 'none',
                created_at INTEGER NOT NULL,
                UNIQUE (subject, path)
            );
            CREATE INDEX IF NOT EXISTS idx_token_acl_subject ON token_acl(subject);

            -- What was done, and by whom.
            --
            -- The other logs say what is there; this one says what
            -- happened.  It is the record the person in charge of the
            -- netdisk has to answer with: who deleted this file, who
            -- handed out that key, who changed that rule.
            CREATE TABLE IF NOT EXISTS audit_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                at INTEGER NOT NULL,
                actor TEXT NOT NULL DEFAULT '',
                actor_kind TEXT NOT NULL DEFAULT '',
                action TEXT NOT NULL,
                target TEXT NOT NULL DEFAULT '',
                detail TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_audit_log_at ON audit_log(at DESC);
            "#,
        )
    })?;

    // Columns added after the first schema. SQLite has no
    // ADD COLUMN IF NOT EXISTS, so each one is checked first.
    app.call_sync(|conn| {
        for (table, name, decl) in [
            ("plans", "source", "TEXT NOT NULL DEFAULT ''"),
            ("plans", "decided_at", "INTEGER"),
            ("plans", "executed_at", "INTEGER"),
            // What a key sees where no rule says otherwise: "all" or
            // "none".  The keys that existed before this column was
            // added saw everything, which is what "all" means.
            ("api_tokens", "default_mode", "TEXT NOT NULL DEFAULT 'all'"),
            // Whether this key may run commands in the sandbox.  Off
            // unless somebody says so: the sandbox gives a command the
            // machine, and giving it away is a decision, not a default.
            ("api_tokens", "sandbox", "INTEGER NOT NULL DEFAULT 0"),
            // The ceiling of a key: "read" or "write".  A key whose
            // ceiling is "read" may never change anything, whatever
            // the rules below it say.  The keys that existed before
            // this column was added could do everything.
            ("api_tokens", "max_mode", "TEXT NOT NULL DEFAULT 'write'"),
            // The key's plaintext for the keys signed as "can be
            // viewed again".  NULL means it was signed as "shown
            // once" and only the hash is kept.
            //
            // The hash is still what requests are checked against;
            // this column is a convenience for the person reading the
            // list, so "shown once" is a choice, not a limitation.
            ("api_tokens", "token_plain", "TEXT"),
            // Whether this key may delete for good instead of moving
            // things to the trash.  Off by default: a key is something
            // an agent holds, and an agent that can skip the trash can
            // empty the netdisk with one request.
            ("api_tokens", "allow_permanent_delete", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            let cols: Vec<String> = {
                let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
                let mapped = stmt.query_map([], |row| row.get::<_, String>(1))?;
                mapped.filter_map(Result::ok).collect()
            };
            if !cols.iter().any(|c| c == name) {
                conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {name} {decl}"), [])?;
            }
        }
        Ok(())
    })?;

    search.call_sync(|conn| {
        conn.execute_batch(
            r#"
            CREATE VIRTUAL TABLE IF NOT EXISTS fts_files USING fts5(
                path UNINDEXED,
                name,
                content,
                chunk_idx UNINDEXED,
                tokenize='trigram'
            );
            "#,
        )
    })?;

    index.call_sync(|conn| {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS file_index (
                path TEXT PRIMARY KEY,
                mtime REAL NOT NULL,
                size INTEGER NOT NULL,
                content_hash TEXT,
                indexed_at INTEGER NOT NULL,
                vector_done INTEGER NOT NULL DEFAULT 0,
                chunk_count INTEGER NOT NULL DEFAULT 0,
                skip_reason TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_file_index_mtime ON file_index(mtime);

            CREATE TABLE IF NOT EXISTS image_index (
                path TEXT PRIMARY KEY,
                content_hash TEXT NOT NULL,
                indexed_at INTEGER NOT NULL
            );

            -- Index rows whose file is not there.
            --
            -- A file that was deleted is a file that was deleted.  A
            -- file that is not there because the disk was unplugged is
            -- a different thing entirely, and the difference is the
            -- whole point: the first is the user's business, the
            -- second is a cable.  So a row whose file is missing is
            -- written down here and waited over, rather than being
            -- thrown away behind the user's back.
            CREATE TABLE IF NOT EXISTS missing_index (
                path TEXT PRIMARY KEY,
                first_seen INTEGER NOT NULL,
                last_seen INTEGER NOT NULL
            );
            "#,
        )
    })?;

    Ok(())
}
