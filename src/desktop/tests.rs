use super::*;
use rusqlite::Connection;
use std::fs;

#[test]
fn profiles_are_separate_and_enforced() {
    let mut db = Store::init(Connection::open_in_memory().unwrap(), false).unwrap();
    let p = Provider::Groq;
    let id = db.save(7, p, "one", b"fixture-alpha", "connected").unwrap();
    let other = db.save(9, p, "two", b"fixture-beta", "connected").unwrap();
    assert_ne!(id, other);
    let profile = &db.list(7).unwrap()[0];
    assert!(db.key(9, profile).is_err());
    assert!(db.edit(9, id, None, None, true).is_err());
    assert!(!profile.view().to_string().contains("fixture"));
    assert_eq!(
        db.save(7, p, "updated", b"fixture-new", "connected")
            .unwrap(),
        id
    );
    assert_eq!(&*db.key(7, &db.list(7).unwrap()[0]).unwrap(), "fixture-new");
    db.edit(7, id, Some(false), None, false).unwrap();
    assert!(db.key(7, profile).is_err());
    db.edit(7, id, None, None, true).unwrap();
    assert!(db.list(7).unwrap().is_empty());
    assert_eq!(db.list(9).unwrap().len(), 1);
}

#[cfg(windows)]
#[test]
fn windows_protected_vault_survives_restart() {
    let path = std::env::temp_dir().join(format!("relay-{}.sqlite3", random()));
    let open = || Store::init(Connection::open(&path).unwrap(), true).unwrap();
    let user = 18;
    let r = Route::new(user, Provider::Deepseek, "model");
    let deadline = now() + 180;
    let key = b"fixture-test-secret-0123456789";
    {
        let mut db = open();
        db.save(user, r.scope.provider, "model", key, "connected")
            .unwrap();
        db.set_pref(user, "auto", "yes").unwrap();
        let book = AllowanceManager::default();
        let mut ticket = book
            .consume_or_reject(r.scope, &r.limits, 10, now())
            .unwrap();
        ticket.mark_sent();
        ticket.settle(None);
        book.block(r.scope, deadline);
        db.checkpoint(user, &book).unwrap();
    }
    let bytes = fs::read(&path).unwrap();
    assert!(!bytes.windows(key.len()).any(|x| x == key));
    {
        let db = open();
        let p = &db.list(user).unwrap()[0];
        assert_eq!(db.key(user, p).unwrap().as_bytes(), key);
        assert_eq!(db.pref(user, "auto").unwrap().as_deref(), Some("yes"));
        let book = db.restore(user).unwrap();
        assert_eq!(book.blocked_until(r.scope, now()), Some(deadline));
        assert!(db.restore(19).unwrap().snapshot(19, now()).is_empty());
    }
    fs::remove_file(path).unwrap()
}

#[test]
fn approval_rechecks_preimage_and_saves_backup() {
    let dir = std::env::temp_dir().join(format!("relay-check-{}", random()));
    fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let file = dir.join("README.md");
    fs::write(&file, "first").unwrap();
    let secret = dir.join(".env");
    fs::write(&secret, "unavailable").unwrap();
    let mut d = project::Draft {
        path: "../README.md".into(),
        before: "first".into(),
        after: "new".into(),
    };
    assert!(project::apply(&dir, &d).is_err());
    d.path = "README.md".into();
    fs::write(&file, "fresh").unwrap();
    assert_eq!(project::apply(&dir, &d).unwrap_err().status, 409);
    assert_eq!(fs::read_to_string(&file).unwrap(), "fresh");
    d.before = "fresh".into();
    let bak = dir.join(project::apply(&dir, &d).unwrap());
    assert_eq!(fs::read_to_string(&bak).unwrap(), "fresh");
    assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    assert_eq!(project::snapshot(Some(&dir)).len(), 1);
    for p in [file, secret, bak] {
        fs::remove_file(p).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn an_untrusted_user_id_cannot_be_submitted() {
    assert!(serde_json::from_value::<chat::Chat>(
        json!({"provider":"local","message":"/files","user_id":7})
    )
    .is_err());
    assert!(serde_json::from_value::<Connect>(
        json!({"provider":"groq","model":"test","base_url":"http://example.invalid"})
    )
    .is_err());
}
