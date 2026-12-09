use ayo_core::database::lore::{parse_extraction, ExEntity, ExFact, ExRelation, Extraction};
use ayo_core::database::*;
use ayo_core::timeutil::DAY;
use ayo_core::AyoError;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

fn db() -> (Database, Arc<AtomicI64>) {
    let t = Arc::new(AtomicI64::new(1_800_000_000));
    let t2 = t.clone();
    (Database::open_in_memory().unwrap().with_clock(Arc::new(move || t2.load(Ordering::SeqCst))), t)
}
fn nt(title: &str, p: i64, due: Option<i64>) -> NewTask { NewTask { title: title.into(), priority: p, due_at: due, ..Default::default() } }

#[test]
fn notes_crud_pinning_search_and_like_escaping() {
    let (d, t) = db();
    let a = d.create_note("Shopping", "milk, 100% juice, a_b", "home", None).unwrap();
    t.fetch_add(10, Ordering::SeqCst);
    let b = d.create_note("Ideas", "build a robot", "work", Some("robotics")).unwrap();
    assert_eq!(d.list_notes(None, 10).unwrap()[0].id, b.id, "most recent first");
    d.update_note(&a.id, NotePatch { pinned: Some(true), ..Default::default() }).unwrap();
    assert_eq!(d.list_notes(None, 10).unwrap()[0].id, a.id, "pinned first");
    assert_eq!(d.list_notes(Some("work"), 10).unwrap().len(), 1);
    assert_eq!(d.search_notes("100%", 10).unwrap().len(), 1);
    assert_eq!(d.search_notes("%", 10).unwrap().len(), 1, "wildcards are literals, not patterns");
    assert_eq!(d.search_notes("a_b", 10).unwrap().len(), 1);
    assert!(d.search_notes("a_c", 10).unwrap().is_empty());
    let u = d.update_note(&b.id, NotePatch { body: Some("build a drone".into()), project: Some(None), ..Default::default() }).unwrap();
    assert_eq!((u.body.as_str(), u.project), ("build a drone", None));
    assert!(d.create_note("  ", "x", "", None).is_err());
    assert!(d.delete_note(&a.id).unwrap() && d.get_note(&a.id).unwrap().is_none());
}

#[test]
fn tasks_ordering_filtering_completion_and_due_soon() {
    let (d, t) = db();
    let now = t.load(Ordering::SeqCst);
    let low = d.create_task(nt("low", 0, None)).unwrap();
    let urgent_late = d.create_task(nt("urgent later", 3, Some(now + 5 * DAY))).unwrap();
    let urgent_soon = d.create_task(NewTask { project: Some("p1".into()), ..nt("urgent soon", 3, Some(now + 3600)) }).unwrap();
    let overdue = d.create_task(nt("overdue", 1, Some(now - DAY))).unwrap();
    let order: Vec<_> = d.list_tasks(&TaskFilter::default()).unwrap().into_iter().map(|t| t.title).collect();
    assert_eq!(order, ["urgent soon", "urgent later", "overdue", "low"]);
    assert_eq!(d.list_tasks(&TaskFilter { project: Some("p1".into()), ..Default::default() }).unwrap().len(), 1);
    assert_eq!(d.list_tasks(&TaskFilter { search: Some("OVER".into()), ..Default::default() }).unwrap()[0].id, overdue.id);
    let due: Vec<_> = d.tasks_due_soon(now, 2 * 3600).unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(due, [overdue.id.clone(), urgent_soon.id.clone()], "overdue and due within horizon, soonest first");
    let done = d.set_task_done(&overdue.id, true).unwrap();
    assert!(done.done_at.is_some());
    assert!(!d.list_tasks(&TaskFilter::default()).unwrap().iter().any(|x| x.id == overdue.id));
    assert_eq!(d.list_tasks(&TaskFilter { include_done: true, ..Default::default() }).unwrap().last().unwrap().id, overdue.id, "done tasks sort last");
    assert!(!d.tasks_due_soon(now, 2 * 3600).unwrap().iter().any(|x| x.id == overdue.id), "completed tasks never nag");
    assert!(d.set_task_done(&overdue.id, false).unwrap().done_at.is_none());
    assert!(d.create_task(nt("bad", 9, None)).is_err());
    assert!(d.set_task_done("nope", true).is_err());
    d.delete_task(&low.id).unwrap();
    let _ = urgent_late;
}

#[test]
fn reminders_fire_once_or_recur_without_replaying_missed_occurrences() {
    let (d, t) = db();
    let now = t.load(Ordering::SeqCst);
    let once = d.create_reminder("stand up", "", now + 60, "none", None).unwrap();
    let daily = d.create_reminder("standup", "", now + 60, "daily", None).unwrap();
    assert!(d.due_reminders(now).unwrap().is_empty());
    t.store(now + 61, Ordering::SeqCst);
    assert_eq!(d.due_reminders(now + 61).unwrap().len(), 2);
    d.mark_reminder_fired(&once.id, now + 61).unwrap();
    assert!(!d.get_reminder(&once.id).unwrap().unwrap().enabled);
    // The laptop slept for 3 days: the daily reminder fires once and moves to the next FUTURE occurrence.
    let wake = now + 3 * DAY + 100;
    assert_eq!(d.due_reminders(wake).unwrap().len(), 1);
    d.mark_reminder_fired(&daily.id, wake).unwrap();
    let r = d.get_reminder(&daily.id).unwrap().unwrap();
    assert_eq!(r.due_at, now + 60 + 4 * DAY);
    assert!(d.due_reminders(wake).unwrap().is_empty());
    assert_eq!(r.fired_at, Some(wake));
    assert_eq!(d.list_reminders(false).unwrap().len(), 1);
    assert_eq!(d.list_reminders(true).unwrap().len(), 2);
    assert!(d.create_reminder("x", "", now, "yearly", None).is_err());
    assert!(d.create_reminder("x", "", now, "none", Some("no-such-task")).is_err(), "task link must exist");
}

#[test]
fn reminder_linked_to_task_survives_task_deletion() {
    let (d, t) = db();
    let task = d.create_task(nt("write report", 2, None)).unwrap();
    let r = d.create_reminder("report!", "", t.load(Ordering::SeqCst) + 10, "none", Some(&task.id)).unwrap();
    d.delete_task(&task.id).unwrap();
    assert_eq!(d.get_reminder(&r.id).unwrap().unwrap().task_id, None);
}

#[test]
fn outputs_history_and_cross_search() {
    let (d, t) = db();
    d.create_note("Trip plan", "book flights to Cairo", "", None).unwrap();
    d.create_task(nt("book Cairo hotel", 2, None)).unwrap();
    d.record_output("cairo-summary.md", "markdown", "/home/u/Documents/cairo-summary.md", None, Some("Summary of the Cairo trip")).unwrap();
    t.fetch_add(5, Ordering::SeqCst);
    d.record_output("other.txt", "text", "/home/u/Documents/other.txt", None, None).unwrap();
    assert_eq!(d.list_outputs(10).unwrap()[0].name, "other.txt");
    let hits = d.workspace_search("cairo", 10).unwrap();
    let mut kinds: Vec<_> = hits.iter().map(|h| h.kind).collect();
    kinds.sort();
    assert_eq!(kinds, ["note", "output", "task"]);
    assert!(d.workspace_search("   ", 10).unwrap().is_empty());
}

#[test]
fn workspace_data_persists_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("w.db");
    { let d = Database::open(&p).unwrap(); d.create_note("persist me", "body", "f", None).unwrap(); d.create_task(nt("t", 1, None)).unwrap(); d.create_reminder("r", "", 5, "none", None).unwrap(); }
    let d = Database::open(&p).unwrap();
    assert_eq!((d.list_notes(None, 5).unwrap().len(), d.list_tasks(&TaskFilter::default()).unwrap().len(), d.list_reminders(true).unwrap().len()), (1, 1, 1));
}

// ---------------- Lore Web ----------------

#[test]
fn lore_entities_facts_relations_graph_and_cascade() {
    let (d, _) = db();
    let (rust, created) = d.upsert_entity("Rust", "language", "Systems language").unwrap();
    assert!(created);
    let (again, created) = d.upsert_entity("rust", "LANGUAGE", "").unwrap();
    assert!(!created && again.id == rust.id, "case-insensitive upsert");
    let (tauri, _) = d.upsert_entity("Tauri", "framework", "").unwrap();
    let f = d.add_fact(&rust.id, "Memory safe without a GC", Some("conversation:42"), None).unwrap();
    d.add_fact(&tauri.id, "Uses a system webview", None, None).unwrap();
    let rel = d.add_relation(&tauri.id, &rust.id, "Built With", Some("conversation:42")).unwrap();
    assert_eq!(rel.relation, "built with");
    assert_eq!(d.add_relation(&tauri.id, &rust.id, "built with", None).unwrap().id, rel.id, "duplicate relation is idempotent");
    assert!(d.add_relation(&rust.id, &rust.id, "is", None).is_err());
    assert!(d.add_relation(&rust.id, "ghost", "x", None).is_err());
    let g = d.lore_graph().unwrap();
    assert_eq!((g.nodes.len(), g.edges.len()), (2, 1));
    assert_eq!(g.nodes.iter().find(|n| n.id == rust.id).unwrap().fact_count, 1);
    let det = d.entity_detail(&rust.id).unwrap().unwrap();
    assert_eq!((det.facts.len(), det.relations.len()), (1, 1));
    assert_eq!(det.facts[0].source.as_deref(), Some("conversation:42"), "source attribution kept");
    assert_eq!(d.lore_search("webview", 10).unwrap()[0].id, tauri.id, "search reaches fact text");
    assert_eq!(d.lore_search("Systems", 10).unwrap()[0].id, rust.id);
    let up = d.update_entity(&rust.id, "Rust language", "language", "edited").unwrap();
    assert_eq!(up.description, "edited");
    assert!(d.delete_fact(&f.id).unwrap());
    d.delete_entity(&rust.id).unwrap();
    let g = d.lore_graph().unwrap();
    assert_eq!((g.nodes.len(), g.edges.len()), (1, 0), "relations cascade with their entities");
}

#[test]
fn lore_facts_can_link_to_memories_and_survive_memory_deletion() {
    let (d, _) = db();
    let m = d.save_memory(NewMemory { content: "User studies cardiology".into(), ..Default::default() }).unwrap();
    let (e, _) = d.upsert_entity("Cardiology", "topic", "").unwrap();
    let f = d.add_fact(&e.id, "User is studying it", None, Some(&m.id)).unwrap();
    assert_eq!(d.entity_detail(&e.id).unwrap().unwrap().facts[0].memory_id.as_deref(), Some(m.id.as_str()));
    d.delete_memory(&m.id).unwrap();
    assert_eq!(d.entity_detail(&e.id).unwrap().unwrap().facts[0].memory_id, None);
    assert_eq!(d.entity_detail(&e.id).unwrap().unwrap().facts[0].id, f.id);
    assert!(d.add_fact(&e.id, "x", None, Some("no-such-memory")).is_err());
}

#[test]
fn lore_refuses_sensitive_facts() {
    let (d, _) = db();
    let (e, _) = d.upsert_entity("Router", "device", "").unwrap();
    assert!(matches!(d.add_fact(&e.id, "The wifi password is hunter2", None, None), Err(AyoError::NotApproved(_))));
    assert!(d.add_fact(&e.id, "Located in the hallway", None, None).is_ok());
}

#[test]
fn extraction_parsing_tolerates_fences_and_rejects_garbage() {
    let ok = "Sure! ```json\n{\"entities\":[{\"name\":\"Ada\",\"kind\":\"person\"}],\"facts\":[{\"entity\":\"Ada\",\"text\":\"Wrote the first program\"}],\"relations\":[]}\n``` hope it helps";
    let ex = parse_extraction(ok).unwrap();
    assert_eq!(ex.entities[0].name, "Ada");
    assert!(parse_extraction("no json here").is_err());
    assert!(parse_extraction("{\"entities\": 5}").is_err());
    assert!(parse_extraction("} {").is_err());
    assert_eq!(parse_extraction("{}").unwrap(), Extraction::default());
}

#[test]
fn applying_an_extraction_creates_real_attributed_graph_data_and_skips_bad_items() {
    let (d, _) = db();
    let ex = Extraction {
        entities: vec![ExEntity { name: "Ada Lovelace".into(), kind: "person".into(), description: "Mathematician".into() }, ExEntity { name: "  ".into(), kind: "".into(), description: "".into() }],
        facts: vec![
            ExFact { entity: "Ada Lovelace".into(), text: "Wrote notes on the Analytical Engine".into() },
            ExFact { entity: "Ada Lovelace".into(), text: "Her password is swordfish".into() },
            ExFact { entity: "Unlisted Person".into(), text: "Created implicitly".into() },
        ],
        relations: vec![ExRelation { from: "Ada Lovelace".into(), to: "Analytical Engine".into(), relation: "wrote about".into() }, ExRelation { from: "x".into(), to: "x".into(), relation: "same".into() }],
    };
    let rep = d.apply_extraction(&ex, "conversation:7").unwrap();
    assert_eq!((rep.entities, rep.facts, rep.relations), (3, 2, 1), "{rep:?}");
    assert!(rep.skipped >= 3, "blank entity, sensitive fact and self-relation are skipped: {rep:?}");
    let g = d.lore_graph().unwrap();
    assert_eq!((g.nodes.len(), g.edges.len()), (3, 1));
    assert!(g.edges.iter().all(|e| e.source.as_deref() == Some("conversation:7")));
    let again = d.apply_extraction(&ex, "conversation:7").unwrap();
    assert_eq!(again.entities, 0, "re-applying creates no duplicate entities");
    assert_eq!(d.lore_graph().unwrap().nodes.len(), 3);
}

#[test]
fn migration_to_v3_upgrades_an_older_database() {
    use rusqlite::Connection;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.db");
    {
        let mut c = Connection::open(&path).unwrap();
        ayo_core::database::migrations::migrate_to(&mut c, 2).unwrap();
        c.execute("INSERT INTO memories(id,category,content,content_hash,tags,created_at,updated_at) VALUES('m','core','kept','h','[]',1,1)", []).unwrap();
    }
    let d = Database::open(&path).unwrap();
    assert_eq!(d.schema_version().unwrap(), 3);
    assert_eq!(d.get_memory("m").unwrap().unwrap().content, "kept");
    d.create_note("works after upgrade", "", "", None).unwrap();
}
