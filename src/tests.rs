//! End-to-end test against a real S3 endpoint. Skipped unless
//! `S3_TEST_ENDPOINT`, `S3_TEST_ACCESS_KEY` and `S3_TEST_SECRET_KEY` are set, e.g.
//! against a local `s3s-fs` or MinIO:
//!
//! ```sh
//! S3_TEST_ENDPOINT=http://127.0.0.1:8014 S3_TEST_ACCESS_KEY=… S3_TEST_SECRET_KEY=… cargo test
//! ```

use crate::core::accounts::{Account, AccountKind};
use crate::core::s3::{Pages, Search, Session};
use crate::core::sync::{self, ActionKind, SyncDirection};
use crate::core::transfer::{Direction, Group, Manager, NewTransfer, Resume, Saved, Status};
use std::sync::Arc;
use std::time::Duration;

fn test_account() -> Option<Account> {
    let endpoint = std::env::var("S3_TEST_ENDPOINT").ok()?;
    Some(Account {
        id: "test".into(),
        name: "test".into(),
        kind: AccountKind::Compatible,
        endpoint,
        region: "us-east-1".into(),
        access_key: std::env::var("S3_TEST_ACCESS_KEY").ok()?,
        secret: std::env::var("S3_TEST_SECRET_KEY").ok()?,
        path_style: true,
        read_only: false,
        secret_plain: None,
    })
}

async fn wait_all(m: &Manager) {
    for _ in 0..600 {
        if m.active_count() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("transfers did not finish");
}

fn assert_all_done(m: &Manager) {
    for t in m.snapshot() {
        assert_eq!(t.status(), Status::Done, "{} {:?}", t.key, t.local);
    }
}

/// Nothing listens on this endpoint: the calls must fail before the network.
fn offline_account(read_only: bool) -> Account {
    Account {
        id: "offline".into(),
        kind: AccountKind::Compatible,
        endpoint: "http://127.0.0.1:9".into(),
        region: "us-east-1".into(),
        access_key: "k".into(),
        secret: "s".into(),
        path_style: true,
        read_only,
        ..Default::default()
    }
}

#[tokio::test]
async fn readable_errors() {
    let session = Session::new(offline_account(true));
    let error = session.list_buckets().await.unwrap_err().to_string();
    assert!(error.contains("refused"), "{error}");
    assert!(!error.contains('{'), "debug output in: {error}");
}

/// Resuming a download tells a changed object by the status, which may come
/// without a body to explain it.
#[tokio::test]
async fn errors_say_what_the_service_answered() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let xml = "<Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>";
    for (status, body, expected) in [
        ("412 Precondition Failed", "", "HTTP 412"),
        ("403 Forbidden", xml, "Access Denied (AccessDenied)"),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.read(&mut [0; 4096]).await.unwrap();
            let answer = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            stream.write_all(answer.as_bytes()).await.unwrap();
        });
        let session = Session::new(Account { endpoint, ..offline_account(true) });
        let error = session.get_bytes("b", "k", 10).await.unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[tokio::test]
async fn read_only_blocks_writes() {
    let s = Session::new(offline_account(true));
    let keys = ["k".to_string()];
    let errors = [
        s.create_bucket("b").await.err(),
        s.delete_bucket("b").await.err(),
        s.create_folder("b", "k/").await.err(),
        s.delete_keys("b", &keys).await.err(),
        s.copy_object("b", "k", "b", "k2").await.err(),
        s.copy_tree("b", "k", "b", "k2", true).await.err(),
        s.update_metadata("b", "k", &Default::default()).await.err(),
        s.set_canned_acl("b", "k", true).await.err(),
        s.set_versioning("b", true).await.err(),
        s.delete_version("b", "k", "v").await.err(),
        s.restore_version("b", "k", "v").await.err(),
    ];
    for (i, e) in errors.iter().enumerate() {
        let e = e.as_ref().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains("read-only"), "write {i}: {e}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn read_only_holds_uploads() {
    let session = Session::new(offline_account(true));
    let m = Manager::new(tokio::runtime::Handle::current(), Arc::new(|_| {}), None);
    m.enqueue(session, NewTransfer::new(Direction::Upload, "b".into(), "k".into(), "/nonexistent".into(), 1));
    let t = m.snapshot()[0].clone();
    let settle = || tokio::time::sleep(Duration::from_millis(200));
    settle().await;
    assert_eq!(t.status(), Status::Paused);
    // Resuming does not get around it.
    m.resume(&t);
    settle().await;
    assert_eq!(t.status(), Status::Paused);
    // Writing allowed again: it runs (and fails, as the file does not exist).
    m.set_read_only("offline", false);
    m.resume(&t);
    settle().await;
    assert!(matches!(t.status(), Status::Failed(_)), "{:?}", t.status());
    // Trying the failed ones again runs them (and fails again).
    let failed_at = *t.finished_at.lock().unwrap();
    m.retry_failed();
    settle().await;
    assert!(*t.finished_at.lock().unwrap() > failed_at);
    assert!(matches!(t.status(), Status::Failed(_)), "{:?}", t.status());
    m.remove_account("offline");
    assert!(m.snapshot().is_empty());
}

/// Cancelling must show right away, not when a place in the queue opens.
#[tokio::test(flavor = "multi_thread")]
async fn cancel_does_not_wait_for_a_turn() {
    // Accepts connections and never answers: the first four keep every place.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let account = Account { endpoint: format!("http://{}", silent.local_addr().unwrap()), ..offline_account(false) };
    let session = Session::new(account);
    let m = Manager::new(tokio::runtime::Handle::current(), Arc::new(|_| {}), None);
    let dir = std::env::temp_dir().join(format!("any-browser-turn-{}", std::process::id()));
    let new = |i: usize| NewTransfer::new(Direction::Download, "b".into(), format!("k{i}"), dir.join(format!("k{i}")), 1);
    m.enqueue_all(&session, (0..7).map(new).collect());
    let count = |status: Status| m.snapshot().iter().filter(|t| t.status() == status).count();
    for _ in 0..100 {
        if count(Status::Running) == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let waiting: Vec<_> = m.snapshot().into_iter().filter(|t| t.status() == Status::Queued).collect();
    assert_eq!((count(Status::Running), waiting.len()), (4, 3));
    m.pause(&waiting[0]);
    m.pause(&waiting[1]);
    assert_eq!(m.cancel_all(Some(Group::Paused)), 2);
    m.cancel(&waiting[2]);
    assert_eq!(count(Status::Cancelled), 3);
    // Trying again puts it back in line, and only once.
    m.retry(&waiting[0]);
    assert_eq!(waiting[0].status(), Status::Queued);
    assert_eq!(m.cancel_all(None), 5);
    assert_eq!(waiting[0].status(), Status::Cancelled);
    drop(silent); // hangs up on the four running
    wait_all(&m).await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_all_takes_paused_and_waiting() {
    let dir = std::env::temp_dir().join(format!("any-browser-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = dir.join("transfers.json");
    let session = Session::new(offline_account(false));
    let m = Manager::new(tokio::runtime::Handle::current(), Arc::new(|_| {}), Some(store.clone()));
    let new = |i: usize| NewTransfer::new(Direction::Download, "b".into(), format!("k{i}"), dir.join(format!("k{i}")), 1);
    m.enqueue_all(&session, (0..10).map(new).collect());
    m.pause_all();
    for _ in 0..100 {
        if m.snapshot().iter().all(|t| t.status() == Status::Paused) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(m.snapshot().iter().all(|t| t.status() == Status::Paused));
    // What a paused download leaves behind.
    let part = dir.join("k0.part");
    std::fs::write(&part, b"x").unwrap();
    m.enqueue_all(&session, (10..20).map(new).collect());

    // Only the group asked for; the others go on.
    assert_eq!(m.cancel_all(Some(Group::Paused)), 10);
    assert!(m.snapshot()[10..].iter().all(|t| t.status() != Status::Cancelled));
    assert_eq!(m.cancel_all(None), 10);
    // None of them comes back if the app closes right now.
    let left: Vec<Saved> = serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
    assert!(left.is_empty());
    wait_all(&m).await;
    assert!(m.snapshot().iter().all(|t| t.status() == Status::Cancelled));
    for _ in 0..100 {
        if !part.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!part.exists());
    assert_eq!(m.cancel_all(None), 0);
    m.clear_finished(Some(Group::Failed));
    assert_eq!(m.snapshot().len(), 20);
    m.clear_finished(Some(Group::Finished));
    assert!(m.snapshot().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn end_to_end() {
    let Some(account) = test_account() else {
        eprintln!("S3_TEST_ENDPOINT not set: skipping");
        return;
    };
    let session = Session::new(account);
    let bucket = format!("ab-test-{}", chrono::Utc::now().timestamp_millis());
    let work = std::env::temp_dir().join(&bucket);
    let src = work.join("src");
    std::fs::create_dir_all(src.join("sub")).unwrap();

    // Files: one small, one big enough for multipart (3 parts), one nested.
    let small = b"hello any-browser".to_vec();
    let big: Vec<u8> = (0..20 * 1024 * 1024 + 123).map(|i| (i % 251) as u8).collect();
    std::fs::write(src.join("small.txt"), &small).unwrap();
    std::fs::write(src.join("big.bin"), &big).unwrap();
    std::fs::write(src.join("sub").join("nested.json"), b"{\"a\":1}").unwrap();

    session.create_bucket(&bucket).await.expect("create bucket");
    assert!(session.list_buckets().await.unwrap().iter().any(|b| b.name == bucket));

    // Upload through the transfer queue.
    let rt = tokio::runtime::Handle::current();
    let manager = Manager::new(rt, Arc::new(|_| {}), None);
    for (rel, local) in [
        ("data/small.txt", src.join("small.txt")),
        ("data/big.bin", src.join("big.bin")),
        ("data/sub/nested.json", src.join("sub").join("nested.json")),
    ] {
        manager.enqueue(session.clone(), NewTransfer::new(Direction::Upload, bucket.clone(), rel.into(), local, 0));
    }
    wait_all(&manager).await;
    assert_all_done(&manager);

    // Listing one level shows the folder and the two files.
    let mut entries = Vec::new();
    session
        .list_folder(&bucket, "data/", Pages::first(1), |page, _| entries.extend(page))
        .await
        .unwrap();
    let names: Vec<_> = entries.iter().map(|e| (e.name.as_str(), e.is_dir)).collect();
    assert!(names.contains(&("sub", true)), "{names:?}");
    assert!(names.contains(&("small.txt", false)), "{names:?}");
    let big_entry = entries.iter().find(|e| e.name == "big.bin").unwrap();
    assert_eq!(big_entry.size, big.len() as u64);

    // Folder marker, copy a folder, rename a file.
    session.create_folder(&bucket, "empty/").await.unwrap();
    let copied = session
        .copy_tree(&bucket, "data/", &bucket, "copy/", false)
        .await
        .unwrap();
    assert_eq!(copied, 3);
    session
        .copy_tree(&bucket, "copy/small.txt", &bucket, "copy/renamed.txt", true)
        .await
        .unwrap();
    let keys: Vec<String> = session
        .list_all(&bucket, "copy/")
        .await
        .unwrap()
        .into_iter()
        .map(|o| o.key)
        .collect();
    assert!(keys.contains(&"copy/renamed.txt".to_string()), "{keys:?}");
    assert!(!keys.contains(&"copy/small.txt".to_string()), "{keys:?}");

    // Properties and metadata.
    let props = session.head(&bucket, "data/small.txt").await.unwrap();
    assert_eq!(props.size, small.len() as u64);
    assert_eq!(props.content_type, "text/plain");
    let mut edit = props.clone();
    edit.cache_control = "max-age=60".into();
    edit.metadata = vec![("owner".into(), "tests".into())];
    match session.update_metadata(&bucket, "data/small.txt", &edit).await {
        Ok(()) => {
            let p = session.head(&bucket, "data/small.txt").await.unwrap();
            eprintln!("metadata after update: {:?} cache={}", p.metadata, p.cache_control);
        }
        Err(e) => eprintln!("update_metadata not supported by this server: {e:#}"),
    }

    // Presigned link is produced locally.
    let url = session
        .presign(&bucket, "data/small.txt", Duration::from_secs(3600))
        .await
        .unwrap();
    assert!(url.contains("X-Amz-Signature"), "{url}");

    // Download and compare bytes.
    let dl = work.join("dl");
    manager.enqueue(session.clone(), NewTransfer::new(Direction::Download, bucket.clone(), "data/big.bin".into(), dl.join("big.bin"), 0));
    manager.enqueue(session.clone(), NewTransfer::new(Direction::Download, bucket.clone(), "copy/renamed.txt".into(), dl.join("renamed.txt"), 0));
    wait_all(&manager).await;
    assert_all_done(&manager);
    assert_eq!(std::fs::read(dl.join("big.bin")).unwrap(), big);
    assert_eq!(std::fs::read(dl.join("renamed.txt")).unwrap(), small);

    // Sync: local -> remote finds nothing after an upload; a new file appears.
    std::fs::write(src.join("new.txt"), b"new").unwrap();
    let plan = sync::plan(&session, &bucket, "data/", &src, SyncDirection::LocalToRemote, true)
        .await
        .unwrap();
    let summary: Vec<_> = plan.iter().map(|a| (a.kind, a.rel.as_str())).collect();
    assert_eq!(summary, vec![(ActionKind::Upload, "new.txt")], "{summary:?}");

    // Sync: remote -> empty local folder downloads everything.
    let mirror = work.join("mirror");
    std::fs::create_dir_all(&mirror).unwrap();
    let plan = sync::plan(&session, &bucket, "data/", &mirror, SyncDirection::RemoteToLocal, false)
        .await
        .unwrap();
    assert_eq!(plan.len(), 3, "{plan:?}");
    assert!(plan.iter().all(|a| a.kind == ActionKind::Download));

    // Delete everything, then the bucket.
    let n = session
        .delete_keys(&bucket, &["data/".into(), "copy/".into(), "empty/".into()])
        .await
        .unwrap();
    assert!(n >= 6, "deleted {n}");
    assert!(session.list_all(&bucket, "").await.unwrap().is_empty());
    session.delete_bucket(&bucket).await.unwrap();
    let _ = std::fs::remove_dir_all(&work);
}

/// Transfers pick up where they stopped (also after a restart), pausing
/// works, and search and the trash work against a real server.
#[tokio::test(flavor = "multi_thread")]
async fn resume_search_trash() {
    let Some(account) = test_account() else {
        eprintln!("S3_TEST_ENDPOINT not set: skipping");
        return;
    };
    let session = Session::new(account);
    let bucket = format!("ab-resume-{}", chrono::Utc::now().timestamp_millis());
    let work = std::env::temp_dir().join(&bucket);
    std::fs::create_dir_all(&work).unwrap();
    session.create_bucket(&bucket).await.expect("create bucket");
    let rt = tokio::runtime::Handle::current();
    const MB: usize = 1024 * 1024;

    // A 40 MB file: five 8 MB parts.
    let data: Vec<u8> = (0..40 * MB).map(|i| (i * 7 % 253) as u8).collect();
    let local = work.join("video.bin");
    std::fs::write(&local, &data).unwrap();
    let meta = std::fs::metadata(&local).unwrap();

    // An earlier run sent part 1 and then the app was closed.
    let client = session.client(&bucket).await;
    let key = "media/video.bin".to_string();
    let created = client.create_multipart_upload().bucket(&bucket).key(&key).send().await.unwrap();
    let upload_id = created.upload_id().unwrap().to_string();
    client
        .upload_part()
        .bucket(&bucket)
        .key(&key)
        .upload_id(&upload_id)
        .part_number(1)
        .body(data[..8 * MB].to_vec().into())
        .send()
        .await
        .unwrap();
    let store = work.join("transfers.json");
    let saved = vec![Saved {
        account: "test".into(),
        direction: Direction::Upload,
        bucket: bucket.clone(),
        key: key.clone(),
        local: local.clone(),
        total: data.len() as u64,
        paused: false,
        set_mtime: None,
        resume: Resume {
            upload_id: Some(upload_id),
            source: Some((meta.len(), meta.modified().unwrap())),
            etag: None,
        },
    }];
    std::fs::write(&store, serde_json::to_vec(&saved).unwrap()).unwrap();
    let manager = Manager::new(rt.clone(), Arc::new(|_| {}), Some(store.clone()));
    assert_eq!(manager.restore(|_| Some(session.clone())), 1);
    wait_all(&manager).await;
    assert_all_done(&manager);
    let up = manager.snapshot()[0].clone();
    eprintln!("upload resumed from {} bytes", up.resumed_from());
    assert_eq!(up.resumed_from(), 8 * MB as u64, "the upload should skip the part already sent");
    let (back, total) = session.get_bytes(&bucket, &key, data.len() as u64).await.unwrap();
    assert_eq!(total, data.len() as u64);
    assert!(back == data, "uploaded bytes differ");
    // Finished transfers are not kept in the saved queue.
    let left: Vec<Saved> = serde_json::from_str(&std::fs::read_to_string(&store).unwrap()).unwrap();
    assert!(left.is_empty());

    // A download that had received 3 MB before the app closed.
    let etag = session.head(&bucket, &key).await.unwrap().etag;
    let dl = work.join("dl").join("video.bin");
    std::fs::create_dir_all(dl.parent().unwrap()).unwrap();
    std::fs::write(dl.with_extension("bin.part"), &data[..3 * MB]).unwrap();
    let saved = vec![Saved {
        account: "test".into(),
        direction: Direction::Download,
        bucket: bucket.clone(),
        key: key.clone(),
        local: dl.clone(),
        total: data.len() as u64,
        paused: false,
        set_mtime: None,
        resume: Resume { upload_id: None, source: None, etag: Some(etag) },
    }];
    std::fs::write(&store, serde_json::to_vec(&saved).unwrap()).unwrap();
    let manager = Manager::new(rt.clone(), Arc::new(|_| {}), Some(store.clone()));
    assert_eq!(manager.restore(|_| Some(session.clone())), 1);
    wait_all(&manager).await;
    assert_all_done(&manager);
    let down = manager.snapshot()[0].clone();
    eprintln!("download resumed from {} bytes", down.resumed_from());
    assert_eq!(down.resumed_from(), 3 * MB as u64, "the download should continue from the partial file");
    assert!(std::fs::read(&dl).unwrap() == data, "downloaded bytes differ");

    // Pause and resume.
    let dl2 = work.join("dl").join("again.bin");
    let manager = Manager::new(rt.clone(), Arc::new(|_| {}), None);
    manager.enqueue(session.clone(), NewTransfer::new(Direction::Download, bucket.clone(), key.clone(), dl2.clone(), 0));
    let t = manager.snapshot()[0].clone();
    manager.pause(&t);
    for _ in 0..100 {
        if t.status() == Status::Paused {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(t.status(), Status::Paused);
    assert!(!dl2.exists());
    manager.resume(&t);
    wait_all(&manager).await;
    assert_all_done(&manager);
    assert!(std::fs::read(&dl2).unwrap() == data);

    // Search finds files and folders by name anywhere in the bucket.
    session.create_folder(&bucket, "docs/relatorios/").await.unwrap();
    client.put_object().bucket(&bucket).key("docs/relatorios/Video final.txt").body(b"x".to_vec().into()).send().await.unwrap();
    let mut found = Vec::new();
    let mut next = None;
    session
        .search(&bucket, "", Search::new("video", 100), Pages::first(9), |e, n| {
            found.extend(e);
            next = n;
        })
        .await
        .unwrap();
    assert!(next.is_none());
    let mut keys: Vec<_> = found.iter().map(|e| e.key.as_str()).collect();
    keys.sort();
    assert_eq!(keys, vec!["docs/relatorios/Video final.txt", "media/video.bin"]);
    let mut found = Vec::new();
    session.search(&bucket, "", Search::new("relat", 100), Pages::first(9), |e, _| found.extend(e)).await.unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].is_dir && found[0].key == "docs/relatorios/");

    // Trash: a folder goes in and comes back intact, and stays out of search.
    let in_trash = crate::core::trash::trash_key("docs/", 1, 1);
    session.copy_tree(&bucket, "docs/", &bucket, &in_trash, true).await.unwrap();
    assert!(session.list_all(&bucket, "docs/").await.unwrap().is_empty());
    let mut found = Vec::new();
    session.search(&bucket, "", Search::new("final", 100), Pages::first(9), |e, _| found.extend(e)).await.unwrap();
    assert!(found.is_empty(), "{found:?}");
    let mut folders = Vec::new();
    session.list_folder(&bucket, crate::core::trash::PREFIX, Pages::first(9), |e, _| folders.extend(e)).await.unwrap();
    let shown: Vec<_> = folders.iter().filter_map(crate::core::trash::entry_for).collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].name, "docs");
    let (original, _) = crate::core::trash::parse(&shown[0].key).unwrap();
    session.copy_tree(&bucket, &shown[0].key, &bucket, &original, true).await.unwrap();
    assert!(session.head(&bucket, "docs/relatorios/Video final.txt").await.is_ok());
    session.delete_keys(&bucket, &[crate::core::trash::PREFIX.to_string()]).await.unwrap();

    session.delete_keys(&bucket, &["docs/".into(), "media/".into()]).await.unwrap();
    assert!(session.list_all(&bucket, "").await.unwrap().is_empty(), "{:?}", session.list_all(&bucket, "").await.unwrap());
    session.delete_bucket(&bucket).await.unwrap();
    let _ = std::fs::remove_dir_all(&work);
}

/// Listing stops at the pages asked for and continues where it stopped.
#[tokio::test(flavor = "multi_thread")]
async fn paged_listing() {
    let Some(account) = test_account() else {
        eprintln!("S3_TEST_ENDPOINT not set: skipping");
        return;
    };
    let session = Session::new(account);
    let bucket = format!("ab-pages-{}", chrono::Utc::now().timestamp_millis());
    session.create_bucket(&bucket).await.unwrap();
    const N: usize = 2500;
    let mut set = tokio::task::JoinSet::new();
    for w in 0..25 {
        let (s, b) = (session.clone(), bucket.clone());
        set.spawn(async move {
            for i in (w..N).step_by(25) {
                s.create_folder(&b, &format!("p/item-{i:04}")).await.unwrap();
            }
        });
    }
    while let Some(r) = set.join_next().await {
        r.unwrap();
    }

    // (keys, requests, where to continue)
    let list = async |pages: Pages| {
        let (mut keys, mut calls, mut next) = (Vec::new(), 0, None);
        session
            .list_folder(&bucket, "p/", pages, |e, n| {
                keys.extend(e.into_iter().map(|e| e.key));
                calls += 1;
                next = n;
            })
            .await
            .unwrap();
        (keys, calls, next)
    };
    let (mut keys, calls, next) = list(Pages::first(1)).await;
    assert_eq!((keys.len(), calls, next.is_some()), (1000, 1, true));
    let (rest, calls, next) = list(Pages { from: next, max: usize::MAX, until: None }).await;
    assert_eq!((rest.len(), calls, next.is_none()), (1500, 2, true));
    keys.extend(rest);
    keys.dedup();
    assert_eq!(keys.len(), N);
    // Goes on until the wanted key, and not further.
    let (keys, calls, next) = list(Pages { until: Some("p/item-1500".into()), ..Pages::first(1) }).await;
    assert_eq!((keys.len(), calls, next.is_some()), (2000, 2, true));

    // A search stops at its page budget and continues from there.
    let (mut found, mut next) = (Vec::new(), None);
    session
        .search(&bucket, "", Search::new("item-2499", 100), Pages::first(1), |e, n| {
            found.extend(e);
            next = n;
        })
        .await
        .unwrap();
    assert!(found.is_empty() && next.is_some());
    let pages = Pages { from: next, ..Pages::first(9) };
    session.search(&bucket, "", Search::new("item-2499", 100), pages, |e, _| found.extend(e)).await.unwrap();
    assert_eq!(found.len(), 1);

    assert!(session.exists(&bucket, "p/item-2000").await.unwrap());
    assert!(session.exists(&bucket, "p/").await.unwrap());
    assert!(!session.exists(&bucket, "p/item").await.unwrap());

    session.delete_keys(&bucket, &["p/".to_string()]).await.unwrap();
    session.delete_bucket(&bucket).await.unwrap();
}

#[test]
fn safe_paths() {
    use crate::core::local_files::safe_local_path;
    let root = std::path::Path::new("root");
    assert!(safe_local_path(root, "a/b.txt").is_some());
    assert!(safe_local_path(root, "../evil").is_none());
    assert!(safe_local_path(root, "a/../../evil").is_none());
    assert!(safe_local_path(root, "C:/x").is_none());
    assert!(safe_local_path(root, "").is_none());
}

#[test]
fn copy_source_encoding() {
    assert_eq!(
        crate::core::s3::copy_source("b", "pasta com espaço/ç+1.txt", None),
        "b/pasta%20com%20espa%C3%A7o/%C3%A7%2B1.txt"
    );
}
