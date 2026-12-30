use super::*;
use relay_core::users::{ProviderCredentialService, Sealed};
use ring::hmac;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;
use std::path::PathBuf;
use zeroize::Zeroizing;

pub struct Store {
    db: Connection,
    master: Zeroizing<[u8; 32]>,
    pub persistent: bool,
}
pub struct Profile {
    pub id: u64,
    pub provider: Provider,
    pub model: String,
    pub enabled: bool,
    pub priority: i32,
    pub status: String,
}
impl Profile {
    pub fn route(&self, user: u64) -> Route {
        Route::new(user, self.provider, &self.model)
    }
    pub fn view(&self) -> Value {
        json!({"id":self.id,"provider":self.provider,"mode":if self.provider==Provider::Codex{"oauth_subscription"}else{"api_key"},"model":self.model,"mask":ProviderCredentialService::mask(),"enabled":self.enabled,"priority":self.priority,"status":self.status})
    }
}
fn db_err(_: rusqlite::Error) -> Fault {
    fault(
        500,
        "Не удалось прочитать или сохранить локальную базу. Проверь доступ к папке данных.",
    )
}
fn key_err() -> Fault {
    fault(
        500,
        "Ключ хранилища недоступен. Проверь профиль Windows или RELAY_MASTER_KEY.",
    )
}
#[cfg(windows)]
fn protect(data: &[u8], encrypt: bool) -> Api<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into().map_err(|_| key_err())?,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // DPAPI reads input during this call, allocates a fresh blob and transfers ownership.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return Err(key_err());
        }
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = bytes.to_vec();
        zeroize::Zeroize::zeroize(bytes);
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}
fn master(db: &Connection, persistent: bool) -> Api<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    if !persistent {
        SystemRandom::new()
            .fill(key.as_mut())
            .map_err(|_| key_err())?;
        return Ok(key);
    }
    if let Ok(raw) = std::env::var("RELAY_MASTER_KEY") {
        let decoded = Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(Zeroizing::new(raw).as_bytes())
                .map_err(|_| key_err())?,
        );
        if decoded.len() != 32 {
            return Err(key_err());
        }
        key.copy_from_slice(&decoded);
        return Ok(key);
    }
    #[cfg(windows)]
    {
        let old: Option<Vec<u8>> = db
            .query_row("SELECT wrapped FROM vault WHERE id=1", [], |row| row.get(0))
            .optional()
            .map_err(db_err)?;
        if let Some(old) = old {
            let opened = Zeroizing::new(protect(&old, false)?);
            if opened.len() != 32 {
                return Err(key_err());
            }
            key.copy_from_slice(&opened);
        } else {
            SystemRandom::new()
                .fill(key.as_mut())
                .map_err(|_| key_err())?;
            db.execute(
                "INSERT INTO vault VALUES (1,?1)",
                [protect(key.as_ref(), true)?],
            )
            .map_err(db_err)?;
        }
        Ok(key)
    }
    #[cfg(not(windows))]
    {
        let _ = db;
        Err(key_err())
    }
}
impl Store {
    pub fn open(github: bool) -> Api<Self> {
        let dir = std::env::var_os("RELAY_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Relay").join("v2"))
            });
        let persistent = dir.is_some()
            && (cfg!(windows) || std::env::var_os("RELAY_MASTER_KEY").is_some())
            && std::env::var_os("RELAY_EPHEMERAL").is_none();
        let db = if let Some(dir) = dir.filter(|_| persistent) {
            std::fs::create_dir_all(&dir)
                .map_err(|_| fault(500, "Нет доступа к папке данных Relay."))?;
            Connection::open(dir.join(if github {
                "github.sqlite3"
            } else {
                "desktop.sqlite3"
            }))
            .map_err(db_err)?
        } else {
            Connection::open_in_memory().map_err(db_err)?
        };
        Self::init(db, persistent)
    }
    pub(super) fn init(mut db: Connection, persistent: bool) -> Api<Self> {
        db.busy_timeout(Duration::from_secs(3)).map_err(db_err)?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db_err)?;
        tx.execute_batch("PRAGMA secure_delete=ON;
 CREATE TABLE IF NOT EXISTS vault(id INTEGER PRIMARY KEY,wrapped BLOB NOT NULL);
 CREATE TABLE IF NOT EXISTS profiles(id INTEGER PRIMARY KEY AUTOINCREMENT, uid INTEGER NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL, nonce BLOB, secret BLOB, enabled INTEGER NOT NULL, priority INTEGER NOT NULL,status TEXT NOT NULL,UNIQUE(uid,provider));
 CREATE TABLE IF NOT EXISTS limits(uid INTEGER NOT NULL,provider TEXT NOT NULL,seconds INTEGER NOT NULL,deadline INTEGER NOT NULL,used INTEGER NOT NULL,PRIMARY KEY(uid,provider,seconds));
 CREATE TABLE IF NOT EXISTS prefs(uid INTEGER NOT NULL,k TEXT NOT NULL,v TEXT NOT NULL,PRIMARY KEY(uid,k));").map_err(db_err)?;
        let master = master(&tx, persistent)?;
        let check = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, master.as_ref()),
            b"relay-db-check-v2",
        );
        tx.execute("INSERT OR IGNORE INTO vault VALUES(2,?1)", [check.as_ref()])
            .map_err(db_err)?;
        let marker: Vec<u8> = tx
            .query_row("SELECT wrapped FROM vault WHERE id=2", [], |r| r.get(0))
            .map_err(db_err)?;
        if marker != check.as_ref() {
            return Err(key_err());
        }
        tx.commit().map_err(db_err)?;
        Ok(Self {
            db,
            master,
            persistent,
        })
    }
    fn cipher(&self, user: u64) -> Api<ProviderCredentialService> {
        let tag = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, self.master.as_ref()),
            format!("relay-provider-v2/{user}").as_bytes(),
        );
        ProviderCredentialService::new(tag.as_ref().try_into().map_err(|_| key_err())?, 2)
            .map_err(|_| key_err())
    }
    pub fn list(&self, user: u64) -> Api<Vec<Profile>> {
        let mut stmt=self.db.prepare("SELECT id,provider,model,enabled,priority,status FROM profiles WHERE uid=?1 ORDER BY priority,id").map_err(db_err)?;
        let rows = stmt
            .query_map([user as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, String>(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(db_err)?;
        let mut out = vec![];
        for row in rows {
            let (id, provider, model, enabled, priority, status) = row.map_err(db_err)?;
            out.push(Profile {
                id,
                provider: provider_id(&provider)?,
                model,
                enabled,
                priority,
                status,
            })
        }
        Ok(out)
    }
    pub fn save(
        &mut self,
        user: u64,
        p: Provider,
        model: &str,
        secret: &[u8],
        status: &str,
    ) -> Api<u64> {
        let cipher = self.cipher(user)?;
        let tx = self.db.transaction().map_err(db_err)?;
        let name = provider_name(p);
        let id=tx.query_row("INSERT INTO profiles(uid,provider,model,enabled,priority,status) VALUES (?1,?2,?3,1,10,?4) ON CONFLICT(uid,provider) DO UPDATE SET model=excluded.model,status=excluded.status,enabled=1 RETURNING id",params![user as i64,name,model,status],|r|r.get::<_,i64>(0)).map_err(db_err)? as u64;
        let sealed = cipher
            .seal(Route::new(user, p, model).scope, id, secret)
            .map_err(|_| key_err())?;
        tx.execute(
            "UPDATE profiles SET nonce=?1,secret=?2 WHERE uid=?3 AND id=?4",
            params![
                sealed.nonce.as_slice(),
                sealed.ciphertext,
                user as i64,
                id as i64
            ],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(id)
    }
    pub fn key(&self, user: u64, profile: &Profile) -> Api<Zeroizing<String>> {
        let (nonce, ciphertext): (Vec<u8>, Vec<u8>) = self
            .db
            .query_row(
                "SELECT nonce,secret FROM profiles WHERE uid=?1 AND id=?2 AND enabled=1",
                params![user as i64, profile.id as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(db_err)?;
        let sealed = Sealed {
            nonce: nonce.try_into().map_err(|_| key_err())?,
            ciphertext,
        };
        let bytes = self
            .cipher(user)?
            .open(profile.route(user).scope, profile.id, &sealed)
            .map_err(|_| key_err())?;
        Ok(Zeroizing::new(
            std::str::from_utf8(&bytes)
                .map_err(|_| key_err())?
                .to_owned(),
        ))
    }
    pub fn edit(
        &self,
        user: u64,
        id: u64,
        enabled: Option<bool>,
        priority: Option<i32>,
        delete: bool,
    ) -> Api<()> {
        let n=if delete{self.db.execute("DELETE FROM profiles WHERE uid=?1 AND id=?2",params![user as i64,id as i64])}
 else{self.db.execute("UPDATE profiles SET enabled=coalesce(?3,enabled),priority=coalesce(?4,priority) WHERE uid=?1 AND id=?2",params![user as i64,id as i64,enabled,priority])}.map_err(db_err)?;
        if n == 0 {
            Err(fault(404, "Подключение не найдено."))
        } else {
            Ok(())
        }
    }
    pub fn pref(&self, user: u64, name: &str) -> Api<Option<String>> {
        self.db
            .query_row(
                "SELECT v FROM prefs WHERE uid=?1 AND k=?2",
                params![user as i64, name],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)
    }
    pub fn set_pref(&self, user: u64, name: &str, value: &str) -> Api<()> {
        self.db
            .execute(
                "INSERT OR REPLACE INTO prefs VALUES(?1,?2,?3)",
                params![user as i64, name, value],
            )
            .map_err(db_err)?;
        Ok(())
    }
    pub fn checkpoint(&self, user: u64, book: &AllowanceManager) -> Api<()> {
        for row in book.snapshot(user, now()) {
            self.db
                .execute(
                    "INSERT OR REPLACE INTO limits VALUES(?1,?2,?3,?4,?5)",
                    params![
                        user as i64,
                        provider_name(row.0),
                        row.1 as i64,
                        row.2 as i64,
                        row.3 as i64
                    ],
                )
                .map_err(db_err)?;
        }
        Ok(())
    }
    pub fn restore(&self, user: u64) -> Api<AllowanceManager> {
        let book = AllowanceManager::default();
        let mut q = self
            .db
            .prepare(
                "SELECT provider,seconds,deadline,used FROM limits WHERE uid=?1 AND deadline>?2",
            )
            .map_err(db_err)?;
        for r in q
            .query_map(params![user as i64, now() as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? as u64,
                    r.get::<_, i64>(2)? as u64,
                    r.get::<_, i64>(3)? as u64,
                ))
            })
            .map_err(db_err)?
        {
            let (p, s, t, n) = r.map_err(db_err)?;
            book.restore(Route::new(user, provider_id(&p)?, "").scope, s, t, n);
        }
        Ok(book)
    }
    pub fn profile_map(&self, user: u64) -> Api<BTreeMap<String, Value>> {
        Ok(self
            .list(user)?
            .into_iter()
            .map(|p| (provider_name(p.provider), p.view()))
            .collect())
    }
}
