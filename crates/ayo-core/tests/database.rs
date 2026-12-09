use ayo_core::database::{migrations, *};
use ayo_core::AyoError;
use rusqlite::Connection;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

fn db_with_clock() -> (Arc<Database>, Arc<AtomicI64>) {
    let t = Arc::new(AtomicI64::new(1_000_000));
    let t2 = t.clone();
    let db = Database::open_in_memory().unwrap().with_clock(Arc::new(move || t2.load(Ordering::SeqCst)));
    (Arc::new(db), t)
}
fn nm(content: &str) -> NewMemory { NewMemory { content: content.into(), ..Default::default() } }

// ---------- migrations ----------

#[test]
fn fresh_database_is_at_latest_version() {
    let db = Database::open_in_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), migrations::MIGRATIONS.len());
}

#[test]
fn upgrade_from_v1_preserves_data_and_adds_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    {
        let mut c = Connection::open(&path).unwrap();
        migrations::migrate_to(&mut c, 1).unwrap();
        assert_eq!(migrations::current_version(&c).unwrap(), 1);
        c.execute("INSERT INTO memories(id,category,content,content_hash,tags,created_at,updated_at) VALUES('old1','core','Prefers dark themes','h1','[]',5,5)", []).unwrap();
        c.execute("INSERT INTO conversations(id,title,created_at,updated_at) VALUES('c1','Old chat',1,1)", []).unwrap();
    }
    let db = Database::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), migrations::MIGRATIONS.len());
    let m = db.get_memory("old1").unwrap().unwrap();
    assert_eq!(m.content, "Prefers dark themes");
    assert!(!m.sensitive && m.source.is_none(), "v2 columns default correctly");
    assert_eq!(db.list_conversations(10).unwrap()[0].title, "Old chat");
}

#[test]
fn refuses_database_from_a_newer_app_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("future.db");
    Connection::open(&path).unwrap().pragma_update(None, "user_version", 99i64).unwrap();
    let e = Database::open(&path).err().unwrap();
    assert!(matches!(&e, AyoError::Database(m) if m.contains("newer")), "{e:?}");
}

#[test]
fn migrations_are_idempotent() {
    let mut c = Connection::open_in_memory().unwrap();
    migrations::migrate(&mut c).unwrap();
    migrations::migrate(&mut c).unwrap();
    assert_eq!(migrations::current_version(&c).unwrap(), migrations::MIGRATIONS.len());
}

#[test]
fn data_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/dir/ayo.db"); // parent dirs are created
    let id = { let db = Database::open(&path).unwrap(); db.save_memory(nm("User's editor is Neovim")).unwrap().id };
    let db = Database::open(&path).unwrap();
    assert_eq!(db.get_memory(&id).unwrap().unwrap().content, "User's editor is Neovim");
    assert_eq!(db.search_memories("neovim", 5).unwrap().len(), 1, "FTS index persists");
}

// ---------- memory CRUD / dedupe ----------

#[test]
fn save_get_update_delete() {
    let (db, _) = db_with_clock();
    let out = db.save_memory(NewMemory { category: Some(Category::Core), content: "  Likes concise answers  ".into(), tags: vec!["Style".into(), "style".into(), " ".into()], ..Default::default() }).unwrap();
    assert!(out.created);
    let m = db.get_memory(&out.id).unwrap().unwrap();
    assert_eq!((m.content.as_str(), m.category, m.tags.clone()), ("Likes concise answers", Category::Core, vec!["style".to_string()]));
    let u = db.update_memory(&out.id, MemoryPatch { content: Some("Likes very concise answers".into()), category: Some(Category::Active), ..Default::default() }).unwrap();
    assert_eq!((u.content.as_str(), u.category), ("Likes very concise answers", Category::Active));
    assert!(db.delete_memory(&out.id).unwrap());
    assert!(!db.delete_memory(&out.id).unwrap());
    assert!(db.get_memory(&out.id).unwrap().is_none());
}

#[test]
fn duplicates_are_merged_not_duplicated() {
    let (db, t) = db_with_clock();
    let a = db.save_memory(NewMemory { content: "I use Fedora on my laptop.".into(), tags: vec!["os".into()], ..Default::default() }).unwrap();
    t.store(2_000_000, Ordering::SeqCst);
    let b = db.save_memory(NewMemory { category: Some(Category::Core), content: "  i USE   fedora on my laptop!  ".into(), tags: vec!["laptop".into()], ..Default::default() }).unwrap();
    assert_eq!(a.id, b.id);
    assert!(!b.created);
    let m = db.get_memory(&a.id).unwrap().unwrap();
    assert_eq!(m.tags, vec!["os", "laptop"]);
    assert_eq!(m.category, Category::Core, "re-saving as core promotes it");
    assert_eq!(m.updated_at, 2_000_000);
    assert_eq!(db.list_memories(None, 10).unwrap().len(), 1);
}

#[test]
fn update_cannot_collide_with_another_memory() {
    let (db, _) = db_with_clock();
    db.save_memory(nm("alpha")).unwrap();
    let b = db.save_memory(nm("beta")).unwrap();
    let e = db.update_memory(&b.id, MemoryPatch { content: Some("ALPHA".into()), ..Default::default() }).err().unwrap();
    assert!(matches!(e, AyoError::InvalidInput(_)));
    assert_eq!(db.get_memory(&b.id).unwrap().unwrap().content, "beta");
}

#[test]
fn input_validation() {
    let (db, _) = db_with_clock();
    assert!(db.save_memory(nm("   ")).is_err());
    assert!(db.save_memory(nm(&"x".repeat(4001))).is_err());
    assert!(db.save_memory(NewMemory { content: "ok".into(), tags: (0..17).map(|i| format!("t{i}")).collect(), ..Default::default() }).is_err());
    assert!(db.update_memory("missing", MemoryPatch::default()).is_err());
}

// ---------- search ----------

#[test]
fn search_ranks_and_follows_updates_and_deletes() {
    let (db, _) = db_with_clock();
    let a = db.save_memory(nm("The user writes Rust for desktop apps")).unwrap();
    db.save_memory(nm("The user cooks pasta on Sundays")).unwrap();
    let hits = db.search_memories("what rust projects", 5).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].memory.id, a.id);
    assert_eq!(db.search_memories("desk", 5).unwrap().len(), 1, "prefix matching");

    db.update_memory(&a.id, MemoryPatch { content: Some("The user writes Go for servers".into()), ..Default::default() }).unwrap();
    assert!(db.search_memories("rust", 5).unwrap().is_empty(), "old text leaves the index");
    assert_eq!(db.search_memories("golang go", 5).unwrap().len(), 1);
    db.delete_memory(&a.id).unwrap();
    assert!(db.search_memories("servers", 5).unwrap().is_empty());
}

#[test]
fn search_is_safe_against_fts_syntax_injection() {
    let (db, _) = db_with_clock();
    db.save_memory(nm("quoted \"thing\" and a-b c*d")).unwrap();
    for q in ["\"", "\"unterminated", "a AND OR NOT", "foo*bar(", "col:val", "NEAR(a b)", "'; DROP TABLE memories;--", "", "   ", "!!!"] {
        assert!(db.search_memories(q, 5).is_ok(), "query {q:?} must not error");
    }
    assert_eq!(db.list_memories(None, 5).unwrap().len(), 1);
}

#[test]
fn search_handles_unicode() {
    let (db, _) = db_with_clock();
    db.save_memory(nm("Der Benutzer wohnt in Zürich")).unwrap();
    db.save_memory(nm("المستخدم يعيش في الإسكندرية")).unwrap();
    assert_eq!(db.search_memories("zurich", 5).unwrap().len(), 1, "diacritics folded");
    assert_eq!(db.search_memories("الإسكندرية", 5).unwrap().len(), 1);
}

// ---------- expiry, ageing, context ----------

#[test]
fn expired_memories_are_hidden_and_purged() {
    let (db, t) = db_with_clock();
    let keep = db.save_memory(nm("permanent fact")).unwrap();
    let temp = db.save_memory(NewMemory { content: "temporary fact".into(), expires_at: Some(1_000_100), ..Default::default() }).unwrap();
    assert_eq!(db.search_memories("fact", 5).unwrap().len(), 2);
    t.store(1_000_200, Ordering::SeqCst);
    let hits = db.search_memories("fact", 5).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].memory.id, keep.id);
    assert_eq!(db.list_memories(None, 10).unwrap().len(), 1);
    assert_eq!(db.purge_expired().unwrap(), 1);
    assert!(db.get_memory(&temp.id).unwrap().is_none());
}

#[test]
fn stale_recent_memories_are_archived_but_core_is_not() {
    let (db, t) = db_with_clock();
    let r = db.save_memory(NewMemory { category: Some(Category::Recent), content: "old chat topic".into(), ..Default::default() }).unwrap();
    let c = db.save_memory(NewMemory { category: Some(Category::Core), content: "core pref".into(), ..Default::default() }).unwrap();
    t.store(1_000_000 + 100 * 86_400, Ordering::SeqCst);
    assert_eq!(db.archive_stale(30 * 86_400).unwrap(), 1);
    assert_eq!(db.get_memory(&r.id).unwrap().unwrap().category, Category::Archive);
    assert_eq!(db.get_memory(&c.id).unwrap().unwrap().category, Category::Core);
    assert_eq!(db.search_memories("topic", 5).unwrap().len(), 1, "archived memories stay searchable");
}

#[test]
fn prompt_context_includes_core_and_hits_but_never_sensitive() {
    let (db, _) = db_with_clock();
    db.save_memory(NewMemory { category: Some(Category::Core), content: "Prefers metric units".into(), ..Default::default() }).unwrap();
    db.save_memory(nm("Works on the harbor dashboard project")).unwrap();
    db.save_memory(nm("The wifi password for the harbor office is hunter2")).unwrap();
    let (ctx, ids) = db.context_for_prompt("harbor status", 1000).unwrap();
    assert!(ctx.contains("metric units") && ctx.contains("harbor dashboard"));
    assert!(!ctx.contains("hunter2"), "sensitive memories must not be auto-injected");
    assert_eq!(ids.len(), 2);
    let (small, _) = db.context_for_prompt("harbor", 30).unwrap();
    assert!(small.chars().count() <= 30);
}

// ---------- graph / links ----------

#[test]
fn links_are_undirected_unique_and_cascade() {
    let (db, _) = db_with_clock();
    let a = db.save_memory(nm("project: atlas")).unwrap().id;
    let b = db.save_memory(nm("uses postgres")).unwrap().id;
    let c = db.save_memory(nm("deadline friday")).unwrap().id;
    db.link_memories(&a, &b, "uses").unwrap();
    db.link_memories(&b, &a, "uses").unwrap(); // same edge, reversed
    db.link_memories(&a, &c, "").unwrap();
    assert!(db.link_memories(&a, &a, "x").is_err());
    assert!(db.link_memories(&a, "ghost", "x").is_err(), "foreign key enforced");
    let g = db.graph().unwrap();
    assert_eq!((g.nodes.len(), g.edges.len()), (3, 2));
    assert!(g.edges.iter().any(|e| e.relation == "related"));
    db.delete_memory(&b).unwrap();
    assert_eq!(db.graph().unwrap().edges.len(), 1, "edges to deleted memories cascade");
    assert_eq!(db.unlink_memories(&c, &a).unwrap(), 1);
}

// ---------- export / import ----------

#[test]
fn export_import_roundtrip_with_dedupe() {
    let (src, _) = db_with_clock();
    let a = src.save_memory(NewMemory { category: Some(Category::Core), content: "likes tea".into(), tags: vec!["food".into()], ..Default::default() }).unwrap().id;
    let b = src.save_memory(nm("lives in Alexandria")).unwrap().id;
    src.link_memories(&a, &b, "context").unwrap();
    let json = src.export_memories_json().unwrap();

    let (dst, _) = db_with_clock();
    dst.save_memory(nm("Likes tea!")).unwrap(); // pre-existing duplicate
    let r = dst.import_memories_json(&json).unwrap();
    assert_eq!((r.added, r.skipped_duplicates, r.links_added), (1, 1, 1));
    let g = dst.graph().unwrap();
    assert_eq!((g.nodes.len(), g.edges.len()), (2, 1));
    assert_eq!(dst.import_memories_json(&json).unwrap().added, 0, "re-import is a no-op");
    assert!(dst.import_memories_json("{not json").is_err());
    assert!(dst.import_memories_json(r#"{"version":9,"memories":[],"links":[]}"#).is_err());
}

// ---------- conversations / settings / wipe ----------

#[test]
fn conversations_store_ordered_messages_and_autotitle() {
    let (db, t) = db_with_clock();
    let c1 = db.create_conversation(None).unwrap();
    t.store(1_000_010, Ordering::SeqCst);
    let c2 = db.create_conversation(Some("Pinned topic")).unwrap();
    t.store(1_000_020, Ordering::SeqCst); // c1 receives messages later than c2 was created
    db.append_message(&c1, "system", "be nice", None).unwrap();
    db.append_message(&c1, "user", "How do I list files\nin Rust?", None).unwrap();
    db.append_message(&c1, "assistant", "Use std::fs::read_dir", Some("thinking...")).unwrap();
    let list = db.list_conversations(10).unwrap();
    assert_eq!(list[0].id, c1, "most recently updated first");
    assert_eq!(list[0].title, "How do I list files in Rust?");
    assert_eq!(list[0].message_count, 3);
    assert_eq!(list[1].title, "Pinned topic");
    let msgs = db.conversation_messages(&c1).unwrap();
    assert_eq!(msgs.iter().map(|m| m.role.as_str()).collect::<Vec<_>>(), ["system", "user", "assistant"]);
    assert_eq!(msgs[2].reasoning.as_deref(), Some("thinking..."));
    assert!(db.append_message(&c1, "hacker", "x", None).is_err());
    assert!(db.append_message("nope", "user", "x", None).is_err());
    assert!(db.delete_conversation(&c2).unwrap());
    db.delete_conversation(&c1).unwrap();
    assert!(db.conversation_messages(&c1).unwrap().is_empty(), "messages cascade");
}

#[test]
fn settings_roundtrip_and_upsert() {
    let db = Database::open_in_memory().unwrap();
    assert_eq!(db.get_setting("theme").unwrap(), None);
    db.set_setting("theme", "dark").unwrap();
    db.set_setting("theme", "light").unwrap();
    assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("light"));
}

#[test]
fn wipe_removes_user_data_keeps_settings_and_index_is_consistent() {
    let (db, _) = db_with_clock();
    db.save_memory(nm("secretive banana fact")).unwrap();
    db.create_conversation(Some("x")).unwrap();
    db.set_setting("k", "v").unwrap();
    db.wipe_user_data().unwrap();
    assert!(db.list_memories(None, 10).unwrap().is_empty());
    assert!(db.list_conversations(10).unwrap().is_empty());
    assert!(db.search_memories("banana", 5).unwrap().is_empty());
    assert_eq!(db.get_setting("k").unwrap().as_deref(), Some("v"));
}

// ---------- heuristics ----------

#[test]
fn sensitive_detection() {
    for s in ["my password is abc", "card 4111 1111 1111 1111", "SSN 123-45-6789", "nvapi-ABCDEFGHIJKLMN12345", "I was diagnosed with asthma", "-----BEGIN RSA PRIVATE KEY-----"] {
        assert!(looks_sensitive(s), "{s}");
    }
    for s in ["I prefer dark mode", "Meeting on 2026-12-05", "The project has 3 members"] {
        assert!(!looks_sensitive(s), "{s}");
    }
}

#[test]
fn candidate_extraction_finds_only_memorable_statements() {
    let c = extract_candidates("Hi there. Remember that I deploy on Fridays. What is the weather? I prefer tabs over spaces! My name is Sam");
    assert_eq!(c, ["Remember that I deploy on Fridays", "I prefer tabs over spaces", "My name is Sam"]);
    assert!(extract_candidates("How do I sort a vector?").is_empty());
}

// ---------- persistence policy (incognito, sensitive confirmation) ----------

#[test]
fn incognito_blocks_new_persistence_but_keeps_existing_data() {
    let (db, _) = db_with_clock();
    let p = Persistence::new(db.clone());
    let cid = p.start_conversation(Some("normal")).unwrap().unwrap();
    assert!(p.record_message(Some(&cid), "user", "hello", None).unwrap());
    p.save_memory(nm("existing memory"), false).unwrap();

    p.set_incognito(true);
    assert!(p.is_incognito());
    assert!(matches!(p.save_memory(nm("new secret thing"), true), Err(AyoError::PermissionDenied(_))));
    assert_eq!(p.start_conversation(Some("hidden")).unwrap(), None);
    assert!(!p.record_message(Some(&cid), "user", "should not be stored", None).unwrap());
    assert!(!p.record_message(None, "user", "nor this", None).unwrap());
    assert_eq!(db.conversation_messages(&cid).unwrap().len(), 1);
    assert_eq!(db.list_conversations(10).unwrap().len(), 1);
    assert_eq!(db.list_memories(None, 10).unwrap().len(), 1, "existing memory untouched");
    // reading context works but does not bump usage counters
    let before = db.list_memories(None, 10).unwrap()[0].access_count;
    assert!(p.prompt_context("existing", 500).unwrap().contains("existing memory"));
    assert_eq!(db.list_memories(None, 10).unwrap()[0].access_count, before);

    p.set_incognito(false);
    p.save_memory(nm("saved after leaving incognito"), false).unwrap();
    assert!(Persistence::new(db).is_incognito() == false, "a fresh process starts non-incognito");
}

#[test]
fn sensitive_memories_require_explicit_confirmation() {
    let (db, _) = db_with_clock();
    let p = Persistence::new(db.clone());
    let e = p.save_memory(nm("my bank account PIN code is 4921"), false).err().unwrap();
    assert!(matches!(e, AyoError::NotApproved(_)));
    assert!(db.list_memories(None, 10).unwrap().is_empty());
    let out = p.save_memory(nm("my bank account PIN code is 4921"), true).unwrap();
    assert!(db.get_memory(&out.id).unwrap().unwrap().sensitive);
}
