use super::*;
use crate::manifest::{MAX_CATALOG, MAX_PACKAGE, sha256};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{collections::HashSet, fs};
use tempfile::{TempDir, tempdir};

const RUST: &str = "fixture.rust";
const PYTHON: &str = "fixture.python";

fn fresh() -> (TempDir, Registry) {
    let dir = tempdir().unwrap();
    let registry = Registry::open(dir.path()).unwrap();
    (dir, registry)
}

fn package_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/packages")
}

fn bytes(id: &str) -> Vec<u8> {
    let original = match id {
        RUST => "forge.rust-tools",
        PYTHON => "forge.python-data",
        _ => unreachable!(),
    };
    // Old release artifacts are immutable. Future upgrades or retirements
    // in the live catalog must not change these lifecycle fixtures.
    let raw = fs::read(package_dir().join(original).join("1.0.0.json")).unwrap();
    let mut package: Value = serde_json::from_slice(&raw).unwrap();
    package["metadata"]["id"] = json!(id);
    serde_json::to_vec(&package).unwrap()
}

fn fixture() -> &'static Catalog {
    static CATALOG: LazyLock<Catalog> = LazyLock::new(|| Catalog {
        schema: 1,
        revision: bundled().revision + 1,
        extensions: [RUST, PYTHON]
            .into_iter()
            .map(|id| review(&bytes(id)))
            .collect(),
    });
    &CATALOG
}

fn setup() -> (TempDir, Registry) {
    let (dir, registry) = fresh();
    (dir, catalog(&registry, fixture()).unwrap())
}

fn review(raw: &[u8]) -> Listing {
    let package: Value = serde_json::from_slice(raw).unwrap();
    let data = &package["contributions"];
    let mut listing: Listing = serde_json::from_value(json!({
        "metadata": package["metadata"],
        "bytes": raw.len(), "sha256": sha256(raw),
        "snippets": [], "templates": [], "prompts": [],
    }))
    .unwrap();
    for snippet in data["snippets"].as_array().unwrap() {
        listing.snippets.push(SnippetInfo {
            title: snippet["title"].as_str().unwrap().to_owned(),
            language: snippet["language"].as_str().unwrap().to_owned(),
            prefix: snippet["prefix"].as_str().unwrap().to_owned(),
        });
    }
    for template in data["templates"].as_array().unwrap() {
        listing.templates.push(TemplateInfo {
            title: template["title"].as_str().unwrap().to_owned(),
            name: template["name"].as_str().unwrap().to_owned(),
        });
    }
    for prompt in data["prompts"].as_array().unwrap() {
        listing
            .prompts
            .push(prompt["title"].as_str().unwrap().to_owned());
    }
    listing.validate().unwrap();
    listing.verify(raw).unwrap();
    listing
}

fn public_bytes(pin: &Listing) -> Vec<u8> {
    let id = &pin.metadata.id;
    fs::read(
        package_dir()
            .join(id)
            .join(format!("{}.json", pin.metadata.version)),
    )
    .unwrap()
}

fn install(registry: &Registry, id: &str) -> Registry {
    registry.apply(Some(id), &bytes(id), || false).unwrap()
}

fn catalog(registry: &Registry, next: &Catalog) -> Result<Registry> {
    registry.apply(None, &serde_json::to_vec(next).unwrap(), || false)
}

fn pin(listing: &mut Listing, raw: &[u8]) {
    listing.bytes = raw.len();
    listing.sha256 = sha256(raw);
}

fn upgrade(version: &str, min_forge: &str) -> (Catalog, Vec<u8>) {
    let mut next = fixture().clone();
    next.revision += 1;
    let row = next
        .extensions
        .iter_mut()
        .find(|l| l.metadata.id == RUST)
        .unwrap();
    let mut raw: Value = serde_json::from_slice(&bytes(RUST)).unwrap();
    row.metadata.version = Version::parse(version).unwrap();
    row.metadata.min_forge = Version::parse(min_forge).unwrap();
    raw["metadata"] = json!(row.metadata);
    raw["contributions"]["snippets"][0]["body"] = json!("// A replacement snippet");
    let data = serde_json::to_vec(&raw).unwrap();
    pin(row, &data);
    (next, data)
}

#[test]
fn all_published_files_and_catalog_pins_validate_without_running_content() {
    let catalog = bundled();
    let mut active = HashSet::new();
    for dir in fs::read_dir(package_dir()).unwrap() {
        let dir = dir.unwrap();
        assert!(dir.file_type().unwrap().is_dir());
        let id = dir.file_name().into_string().unwrap();
        let mut versions = Vec::new();
        for file in fs::read_dir(dir.path()).unwrap() {
            let file = file.unwrap();
            assert!(file.file_type().unwrap().is_file());
            assert!(file.metadata().unwrap().len() <= MAX_PACKAGE as u64);
            let raw = fs::read(file.path()).unwrap();
            assert!(!raw.contains(&b'\r'), "registry packages use LF");
            let listing = review(&raw);
            assert_eq!(id, listing.metadata.id);
            assert_eq!(
                file.file_name().to_str().unwrap(),
                format!("{}.json", listing.metadata.version)
            );
            versions.push(listing);
        }
        if let Some(row) = catalog.find(&id) {
            let newest = versions.iter().max_by_key(|l| &l.metadata.version).unwrap();
            assert_eq!(row, newest, "regenerate the catalog for {id}");
            active.insert(id);
        }
    }
    assert_eq!(active.len(), catalog.extensions.len());
}

#[test]
fn example_in_the_contributor_guide_is_a_valid_package() {
    let guide = include_str!("../../../extensions/README.md");
    let (_, example) = guide.split_once("```json\n").unwrap();
    let (text, _) = example.split_once("\n```").unwrap();
    review(text.as_bytes());
}

#[test]
fn fresh_profile_is_read_only_and_uses_no_network() {
    let (dir, registry) = fresh();
    assert_eq!(registry.source(), CatalogSource::Bundled);
    assert_eq!(registry.entries().len(), bundled_catalog().len());
    assert_eq!(registry.installed().count(), 0);
    assert_eq!(registry.enabled().count(), 0);
    assert!(registry.entries().iter().all(|e| e.installed().is_none()));
    assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    assert_eq!(registry.reload().unwrap().revision(), bundled().revision);
    assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn every_compatible_bundled_package_installs_and_restarts() {
    let (dir, mut registry) = fresh();
    let mut count = 0;
    for listing in bundled_catalog().iter().filter(|l| l.compatible()) {
        count += 1;
        let id = &listing.metadata.id;
        assert!(registry.entry(id).unwrap().can_install());
        registry = registry
            .commit(Some(id.clone()), public_bytes(listing))
            .await
            .unwrap();
        assert!(registry.entry(id).unwrap().enabled());
        assert!(matches!(
            registry.install(id).await,
            Err(Error::Unavailable)
        ));
    }
    assert_eq!(Registry::open(dir.path()).unwrap().enabled().count(), count);
}

#[test]
fn enabled_actions_restart_disable_remove_and_isolate_profiles() {
    let (dir, registry) = setup();
    install(&install(&registry, RUST), PYTHON);
    let registry = Registry::open(dir.path()).unwrap();
    assert!(
        registry
            .snippets("Rust")
            .any(|(id, s)| id == RUST && s.prefix == "rsfreq")
    );
    assert!(registry.snippets("Python").all(|(id, _)| id != RUST));
    assert!(
        registry
            .templates()
            .any(|(id, t)| id == RUST && t.name == "line_summary.rs")
    );
    assert!(
        registry
            .prompts()
            .any(|(id, p)| id == RUST && !p.body.is_empty())
    );
    let count = registry.enabled().count();
    let disabled = registry.set_enabled(RUST, false).unwrap().reload().unwrap();
    assert_eq!(disabled.enabled().count(), count - 1);
    assert_eq!(
        disabled
            .installed()
            .map(|entry| (entry.id(), entry.enabled()))
            .collect::<HashSet<_>>(),
        HashSet::from([(RUST, false), (PYTHON, true)])
    );
    assert!(!disabled.entry(RUST).unwrap().enabled());
    assert!(disabled.snippets("Rust").all(|(id, _)| id != RUST));
    assert!(disabled.templates().all(|(id, _)| id != RUST));
    assert!(disabled.prompts().all(|(id, _)| id != RUST));
    let enabled = disabled.set_enabled(RUST, true).unwrap();
    assert_eq!(enabled.enabled().count(), count);
    let removed = enabled.remove(RUST).unwrap().reload().unwrap();
    assert_eq!(
        removed.installed().map(Entry::id).collect::<Vec<_>>(),
        [PYTHON]
    );
    assert!(removed.entry(RUST).unwrap().installed().is_none());
    assert!(matches!(removed.remove(RUST), Err(Error::Unavailable)));
    let (_dir, independent) = setup();
    assert_eq!(independent.enabled().count(), 0);
}

#[test]
fn refresh_pins_existing_versions_and_update_preserves_disabled_state() {
    let (dir, registry) = setup();
    let registry = install(&registry, RUST).set_enabled(RUST, false).unwrap();
    let (next, data) = upgrade("1.10.0", "1.0.0");
    catalog(&registry, &next).unwrap();
    let registry = Registry::open(dir.path()).unwrap();
    assert_eq!(registry.source(), CatalogSource::Cached);
    let item = registry.entry(RUST).unwrap();
    assert!(item.update_available());
    assert!(item.can_install());
    assert_eq!(item.installed().unwrap(), fixture().find(RUST).unwrap());
    assert_ne!(item.installed(), item.latest());
    assert!(matches!(
        registry.apply(Some(RUST), &bytes(RUST), || false),
        Err(Error::Integrity)
    ));
    assert_eq!(
        registry.reload().unwrap().entry(RUST).unwrap().installed(),
        item.installed()
    );
    let updated = registry
        .apply(Some(RUST), &data, || false)
        .unwrap()
        .reload()
        .unwrap();
    let item = updated.entry(RUST).unwrap();
    assert!(!item.update_available());
    assert!(!item.enabled());
    assert_eq!(item.installed(), item.latest());
    let enabled = updated.set_enabled(RUST, true).unwrap();
    assert_eq!(
        enabled
            .entry(RUST)
            .unwrap()
            .contributions()
            .unwrap()
            .snippets[0]
            .body,
        "// A replacement snippet"
    );
}

#[tokio::test]
async fn rejects_unsupported_updates_and_unknown_ids_before_network() {
    let (_dir, registry) = setup();
    let registry = install(&registry, RUST);
    let (next, _) = upgrade("2.0.0", "999.0.0");
    let registry = catalog(&registry, &next).unwrap();
    let item = registry.entry(RUST).unwrap();
    assert!(!item.can_install() && !item.update_available());
    assert!(item.enabled());
    assert!(matches!(
        registry.install(RUST).await,
        Err(Error::Incompatible)
    ));
    for id in [
        "",
        "id@1.0.0",
        "../user",
        "unlisted.pack",
        "https://example.invalid",
    ] {
        assert!(matches!(
            registry.install(id).await,
            Err(Error::Unavailable)
        ));
    }
    let registry = registry.remove(RUST).unwrap();
    assert!(matches!(
        registry.install(RUST).await,
        Err(Error::Incompatible)
    ));
}

#[test]
fn semver_order_and_immutable_revisions_prevent_rollbacks_or_replacement() {
    let (_dir, registry) = setup();
    let (mut next, _) = upgrade("1.9.0", "1.0.0");
    let registry = catalog(&registry, &next).unwrap();
    let (mut newer, _) = upgrade("1.10.0", "1.0.0");
    assert!(matches!(catalog(&registry, &newer), Err(Error::Conflict)));
    newer.revision += 1;
    let registry = catalog(&registry, &newer).unwrap();
    assert!(matches!(catalog(&registry, &next), Err(Error::Conflict)));
    next.revision = newer.revision + 1;
    assert!(matches!(catalog(&registry, &next), Err(Error::Conflict)));
    newer.revision += 1;
    newer.extensions[0].sha256 = "0".repeat(64);
    assert!(matches!(catalog(&registry, &newer), Err(Error::Conflict)));
    assert_eq!(registry.reload().unwrap().revision(), registry.revision());
}

#[test]
fn removed_catalog_entries_stay_available_for_local_management() {
    let (_dir, registry) = setup();
    let registry = install(&registry, RUST);
    let mut next = fixture().clone();
    next.revision += 1;
    next.extensions.retain(|l| l.metadata.id != RUST);
    let registry = catalog(&registry, &next).unwrap().reload().unwrap();
    let retired = registry.entry(RUST).unwrap();
    assert!(retired.latest().is_none());
    assert!(retired.enabled());
    assert!(!retired.can_install());
    let disabled = registry.set_enabled(RUST, false).unwrap();
    assert!(disabled.entry(RUST).unwrap().contributions().is_none());
    let removed = disabled.remove(RUST).unwrap().reload().unwrap();
    assert!(removed.entry(RUST).is_none());
}

#[test]
fn stale_writers_and_cancellation_cannot_resurrect_removed_extensions() {
    let (dir, registry) = setup();
    let installed = install(&registry, RUST);
    let concurrent = Registry::open(dir.path()).unwrap();
    let removed = installed.remove(RUST).unwrap();
    assert!(matches!(
        concurrent.set_enabled(RUST, true),
        Err(Error::Stale)
    ));
    assert!(matches!(
        registry.apply(Some(RUST), &bytes(RUST), || false),
        Err(Error::Stale)
    ));
    assert!(matches!(catalog(&concurrent, fixture()), Err(Error::Stale)));
    assert!(matches!(
        removed.apply(Some(RUST), &bytes(RUST), || true),
        Err(Error::Cancelled)
    ));
    assert_eq!(removed.reload().unwrap().enabled().count(), 0);
    assert_eq!(install(&removed, RUST).enabled().count(), 1);
}

#[test]
fn a_reload_after_cancellation_waits_for_a_commit_that_cannot_be_stopped() {
    use std::{sync::mpsc, time::Duration};

    let (_dir, registry) = setup();
    let (pending, reached_commit) = mpsc::channel();
    let (resume, paused) = mpsc::channel();
    let (reading, started) = mpsc::channel();
    let (snapshot, reloaded) = mpsc::channel();
    std::thread::scope(|scope| {
        let writer = registry.clone();
        let write = scope.spawn(move || {
            // Simulate cancellation just after the final check but before
            // SQLite publishes the transaction to other connections.
            writer.apply(Some(RUST), &bytes(RUST), || {
                pending.send(()).unwrap();
                paused.recv_timeout(Duration::from_secs(10)).unwrap();
                false
            })
        });
        reached_commit
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        scope.spawn(move || {
            reading.send(()).unwrap();
            snapshot.send(registry.reload().unwrap()).unwrap();
        });
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let early = reloaded.recv_timeout(Duration::from_millis(100));
        resume.send(()).unwrap();
        let committed = write.join().unwrap().unwrap();
        let observed =
            early.unwrap_or_else(|_| reloaded.recv_timeout(Duration::from_secs(10)).unwrap());
        assert_eq!(observed.generation, committed.generation);
        assert!(observed.entry(RUST).unwrap().enabled());
    });
}

#[test]
fn concurrent_writes_allow_only_one_snapshot_to_commit() {
    for round in 0..12 {
        let (dir, registry) = setup();
        let other = if round % 2 == 0 {
            registry.clone()
        } else {
            Registry::open(dir.path()).unwrap()
        };
        let ready = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let handles = [(&registry, RUST), (&other, PYTHON)].map(|(window, id)| {
                let package = bytes(id);
                let start = &ready;
                scope.spawn(move || {
                    start.wait();
                    window
                        .apply(Some(id), &package, || false)
                        .map(|r| r.generation)
                })
            });
            handles.map(|handle| handle.join().unwrap())
        });
        let [a, b] = &results;
        assert!(
            matches!(
                (a, b),
                (Ok(_), Err(Error::Stale)) | (Err(Error::Stale), Ok(_))
            ),
            "Round {round} expected one commit and one stale writer, got {results:?}"
        );
        let fresh = registry.reload().unwrap();
        assert_eq!(fresh.generation, registry.generation + 1);
        assert_eq!(fresh.enabled().count(), 1);
        for (result, id) in results.iter().zip([RUST, PYTHON]) {
            assert_eq!(fresh.entry(id).unwrap().enabled(), result.is_ok());
        }
    }
}

#[test]
fn malformed_catalog_limits_and_directives_are_rejected() {
    let catalog = json!(fixture());
    let mut changes = vec![
        ("/schema", json!(2)),
        ("/revision", json!(0)),
        ("/extensions", json!([])),
        ("/extensions/0/metadata/author", json!(" ")),
        ("/extensions/0/metadata/license", json!("unknown")),
        ("/extensions/0/metadata/name", json!("a".repeat(65))),
        ("/extensions/0/metadata/readme", json!("<img>")),
        (
            "/extensions/0/metadata/name",
            json!("misleading\u{202e}text"),
        ),
        ("/extensions/0/bytes", json!(0)),
        ("/extensions/0/bytes", json!(MAX_PACKAGE + 1)),
        ("/extensions/0/sha256", json!("0".repeat(63))),
        ("/extensions/0/sha256", json!("X".repeat(64))),
    ];
    for id in [
        "../pkg",
        "Upper.Name",
        "x.y.z",
        "x..y",
        "x.con",
        "x.foo/",
        "x.com7",
        "x..",
        ".foo",
        "x.y%2f",
        "a-b.c--d",
        "a.é",
        "x.y?z",
        "x.y#z",
        "x.y\\z",
    ] {
        changes.push(("/extensions/0/metadata/id", json!(id)));
    }
    for version in [
        "1",
        "1.01.0",
        "v1.0.0",
        "1.0.0-alpha",
        "1.0.0+build",
        "1.0.0/..",
    ] {
        changes.push(("/extensions/0/metadata/version", json!(version)));
    }
    for (pointer, value) in changes {
        let mut bad = catalog.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        assert!(
            Catalog::decode(&serde_json::to_vec(&bad).unwrap()).is_err(),
            "{pointer}"
        );
    }
    let mut extra = catalog.clone();
    extra["extensions"][0]["url"] = json!("https://example.invalid");
    assert!(Catalog::decode(&serde_json::to_vec(&extra).unwrap()).is_err());
    let mut duplicate = fixture().clone();
    duplicate.extensions.push(duplicate.extensions[0].clone());
    assert!(Catalog::decode(&serde_json::to_vec(&duplicate).unwrap()).is_err());
    assert!(Catalog::decode(&vec![0; MAX_CATALOG + 1]).is_err());
    assert!(Catalog::decode(b"{").is_err());
}

#[test]
fn unsafe_or_duplicate_action_names_are_rejected() {
    let original = fixture().find(RUST).unwrap();
    for name in [
        "no_ext",
        "./lib.rs",
        "lib.",
        "lib..rs",
        "C:main.rs",
        "cOn.txt",
        "LPT1.txt",
        ".hidden.rs",
        "/var/file.rs",
        "..\\evil.rs",
        "dir/main.rs",
        "name:stream.rs",
    ] {
        let mut bad = original.clone();
        bad.templates[0].name = name.into();
        assert!(bad.validate().is_err(), "{name}");
    }
    for prefix in ["", "bad prefix", "bad-prefix", "$", "1start", "é"] {
        let mut bad = original.clone();
        bad.snippets[0].prefix = prefix.into();
        assert!(bad.validate().is_err(), "{prefix}");
    }
    let mut bad = original.clone();
    bad.snippets[0].language = "unknown".into();
    assert!(bad.validate().is_err());
    let mut bad = original.clone();
    bad.snippets[1].prefix = bad.snippets[0].prefix.to_uppercase();
    assert!(bad.validate().is_err());
    let mut bad = original.clone();
    bad.prompts.push(bad.templates[0].title.clone());
    assert!(bad.validate().is_err());
    let mut bad = original.clone();
    bad.snippets.clear();
    bad.templates.clear();
    bad.prompts.clear();
    assert!(bad.validate().is_err());
    bad.prompts = (0..49).map(|i| format!("Prompt {i}")).collect();
    assert!(bad.validate().is_err());
}

#[test]
fn digest_alone_is_insufficient_for_package_identity_and_contribution_validation() {
    let original = bytes(RUST);
    let listing = fixture().find(RUST).unwrap();
    assert!(listing.verify(&original[1..]).is_err());
    let mut tampered = original.clone();
    tampered[1] ^= 1;
    assert!(matches!(listing.verify(&tampered), Err(Error::Integrity)));
    for (pointer, value) in [
        ("/schema", json!(2)),
        ("/metadata/id", json!("other.extension")),
        ("/metadata/version", json!("1.0.1")),
        ("/metadata/name", json!("Different")),
        ("/metadata/min_forge", json!("99.0.0")),
        ("/contributions/snippets", json!([])),
        ("/contributions/snippets/0/prefix", json!("other")),
        ("/contributions/snippets/0/body", json!("bad\u{0}text")),
        ("/contributions/snippets/0/body", json!("x".repeat(4097))),
        ("/contributions/templates/0/name", json!("other.rs")),
        ("/contributions/templates/0/body", json!("\t\n ")),
        ("/contributions/prompts/0/title", json!("unexpected prompt")),
        ("/contributions/prompts/0/body", json!("x\u{202a}y")),
    ] {
        let mut invalid: Value = serde_json::from_slice(&original).unwrap();
        *invalid.pointer_mut(pointer).unwrap() = value;
        let raw = serde_json::to_vec(&invalid).unwrap();
        let mut candidate = listing.clone();
        pin(&mut candidate, &raw);
        assert!(candidate.verify(&raw).is_err(), "{pointer}");
    }
    let mut extras: Value = serde_json::from_slice(&original).unwrap();
    extras["contributions"]["on_install"] = json!("run");
    let raw = serde_json::to_vec(&extras).unwrap();
    let mut candidate = listing.clone();
    pin(&mut candidate, &raw);
    assert!(candidate.verify(&raw).is_err());
}

#[test]
fn damaged_cache_or_package_is_isolated_and_repairable() {
    let (_dir, registry) = setup();
    let registry = install(&install(&registry, RUST), PYTHON);
    let db = Connection::open(&registry.profile.database).unwrap();
    db.execute("UPDATE registry SET catalog = X'ffff'", [])
        .unwrap();
    db.execute("UPDATE installed SET package = X'00' WHERE id=?", [RUST])
        .unwrap();
    let registry = registry.reload().unwrap();
    assert_eq!(registry.source(), CatalogSource::InvalidCache);
    assert!(registry.entry(PYTHON).unwrap().enabled());
    let registry = catalog(&registry, fixture()).unwrap();
    let damaged = registry.entry(RUST).unwrap();
    assert!(damaged.damaged());
    assert!(damaged.can_install());
    assert!(damaged.contributions().is_none());
    assert!(registry.entry(PYTHON).unwrap().enabled());
    assert!(matches!(
        registry.set_enabled(RUST, true),
        Err(Error::Integrity)
    ));
    let repaired = install(&registry, RUST);
    assert!(repaired.entry(RUST).unwrap().enabled());
    db.execute("UPDATE installed SET pin = X'ff' WHERE id=?", [PYTHON])
        .unwrap();
    let registry = repaired.reload().unwrap();
    assert_eq!(registry.unreadable(), &[PYTHON]);
    assert_eq!(registry.enabled().count(), 1);
    let removed = registry.remove(PYTHON).unwrap();
    assert!(removed.reload().unwrap().unreadable().is_empty());
}

#[test]
fn a_corrupt_but_parseable_pin_does_not_block_refresh_or_repair() {
    let (_dir, registry) = setup();
    let registry = install(&install(&registry, RUST), PYTHON)
        .set_enabled(RUST, false)
        .unwrap();
    let db = Connection::open(&registry.profile.database).unwrap();
    let mut pin = fixture().find(RUST).unwrap().clone();
    pin.sha256 = "0".repeat(64);
    db.execute(
        "UPDATE installed SET pin = ? WHERE id = ?",
        rusqlite::params![serde_json::to_vec(&pin).unwrap(), RUST],
    )
    .unwrap();

    let registry = registry.reload().unwrap();
    assert!(registry.entry(PYTHON).unwrap().enabled());
    assert!(registry.entry(RUST).unwrap().can_install());
    let refreshed = catalog(&registry, fixture()).unwrap();
    assert!(refreshed.entry(RUST).unwrap().contributions().is_none());
    let repaired = install(&refreshed, RUST).reload().unwrap();
    let entry = repaired.entry(RUST).unwrap();
    assert_eq!(entry.installed(), fixture().find(RUST));
    assert!(!entry.damaged() && !entry.enabled());
    assert!(repaired.unreadable().is_empty());
    assert!(repaired.entry(PYTHON).unwrap().enabled());
}

#[test]
fn a_conflicting_cache_cannot_displace_a_verified_installation_or_block_refresh() {
    let (_dir, registry) = setup();
    let registry = install(&registry, RUST);
    let mut altered = fixture().clone();
    altered.extensions[0].metadata.name = "Damaged name".into();
    let db = Connection::open(&registry.profile.database).unwrap();
    db.execute(
        "UPDATE registry SET catalog = ?",
        [serde_json::to_vec(&altered).unwrap()],
    )
    .unwrap();

    let registry = registry.reload().unwrap();
    assert_eq!(registry.source(), CatalogSource::InvalidCache);
    let item = registry.entry(RUST).unwrap();
    assert!(item.enabled());
    assert_eq!(item.listing(), fixture().find(RUST).unwrap());
    assert!(matches!(catalog(&registry, &altered), Err(Error::Conflict)));
    let recovered = catalog(&registry, fixture()).unwrap().reload().unwrap();
    assert_eq!(recovered.source(), CatalogSource::Cached);
    assert!(recovered.entry(RUST).unwrap().enabled());
}

#[test]
fn unsupported_database_version_never_gets_overwritten() {
    let (_dir, registry) = setup();
    let db = Connection::open(&registry.profile.database).unwrap();
    db.pragma_update(None, "user_version", 77).unwrap();
    assert!(registry.reload().is_err());
    assert!(registry.apply(Some(RUST), &bytes(RUST), || false).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        77
    );
}

#[cfg(unix)]
#[test]
fn storage_rejects_symlinks_and_leaves_external_files_untouched() {
    let (_dir, registry) = fresh();
    let other = tempdir().unwrap();
    let target = other.path().join("other.db");
    fs::write(&target, b"external").unwrap();
    std::os::unix::fs::symlink(&target, &registry.profile.database).unwrap();
    assert!(registry.reload().is_err());
    assert!(catalog(&registry, fixture()).is_err());
    assert_eq!(fs::read(target).unwrap(), b"external");
}

async fn real_download(source: Source) -> Result<()> {
    let dir = tempdir()?;
    let mut registry = Registry::open_from(dir.path(), source)?.refresh().await?;
    assert_eq!(registry.source(), CatalogSource::Cached);
    let ids: Vec<_> = registry
        .entries()
        .iter()
        .filter(|e| e.can_install())
        .map(|e| e.id().to_owned())
        .collect();
    assert!(!ids.is_empty());
    for id in &ids {
        registry = registry.install(id).await?;
        assert!(registry.entry(id).unwrap().enabled());
    }
    let restarted = Registry::open_from(dir.path(), source)?;
    assert_eq!(restarted.enabled().count(), ids.len());
    Ok(())
}

#[tokio::test]
#[ignore = "uses the production GitHub registry and a temporary profile"]
async fn github_main() -> Result<()> {
    real_download(Source::Main).await
}

#[tokio::test]
#[ignore = "uses the staging GitHub registry and a temporary profile"]
async fn github_validation() -> Result<()> {
    real_download(Source::Validation).await
}

#[tokio::test(start_paused = true)]
async fn async_api_handles_bad_responses_timeout_retry_and_update_without_data_loss() {
    let (dir, mut registry) = fresh();
    let (update, data) = upgrade("1.1.0", "1.0.0");
    let reply = |status, content: Vec<u8>| {
        Some(
            http::Response::builder()
                .status(status)
                .body(content)
                .unwrap()
                .into(),
        )
    };
    let replies = [
        reply(200, serde_json::to_vec(fixture()).unwrap()),
        reply(200, bytes(RUST)),
        reply(200, serde_json::to_vec(&update).unwrap()),
        reply(404, vec![]),
        reply(200, vec![0; data.len() + 1]),
        reply(200, vec![0; data.len()]),
        None, // Dropped while still awaiting a response.
        None, // Allowed to run to the time limit.
        reply(200, data),
        reply(200, b"not a catalog".to_vec()),
    ];
    Arc::get_mut(&mut registry.profile).unwrap().remote.replies =
        Some(std::sync::Mutex::new(replies.into()));
    let registry = registry.refresh().await.unwrap();
    let registry = registry
        .install(RUST)
        .await
        .unwrap()
        .refresh()
        .await
        .unwrap();
    assert!(registry.entry(RUST).unwrap().update_available());
    assert!(matches!(
        registry.install(RUST).await,
        Err(Error::Http(404))
    ));
    assert!(matches!(registry.install(RUST).await, Err(Error::TooLarge)));
    assert!(matches!(
        registry.install(RUST).await,
        Err(Error::Integrity)
    ));
    tokio::select! {
        biased;
        _ = registry.install(RUST) => panic!("first delayed response should still be pending"),
        _ = tokio::task::yield_now() => (),
    }
    assert!(matches!(registry.install(RUST).await, Err(Error::Timeout)));
    let unchanged = Registry::open(dir.path()).unwrap();
    let entry = unchanged.entry(RUST).unwrap();
    assert_eq!(entry.installed(), fixture().find(RUST));
    assert!(entry.enabled());
    let updated = registry.install(RUST).await.unwrap();
    assert_eq!(updated.entry(RUST).unwrap().installed(), update.find(RUST));
    assert!(matches!(updated.refresh().await, Err(Error::Invalid(_))));
    assert_eq!(updated.reload().unwrap().revision(), update.revision);
}
