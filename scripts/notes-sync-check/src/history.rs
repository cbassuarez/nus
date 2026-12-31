//! Integration tests exercise the production path. All devices have
//! independent vault keys, home ids and profiles. Only the carrier is shared.
use crate::{
    fixtures::{Device, Pair},
    notes_history::{self as history, choose, conflicts, enabled, set_enabled},
    notes_model::{self as model, sha256, Document},
    notes_session as session,
};
use nus_sync::{notes::Store, Carrier, Folder, Report};
use std::{fs, path::Path};

#[path = "cases.rs"]
mod cases;

fn enable(d: &Device, key: &[u8; 32]) {
    d.select();
    set_enabled(&d.profile, key, true).unwrap();
    assert!(enabled(&d.profile, key));
}

fn run(d: &Device, root: &Path, key: &[u8; 32]) -> Report {
    d.select();
    let f = Folder {
        root: root.to_owned(),
    };
    history::sync(
        &d.profile,
        &d.home.id,
        key,
        false,
        &[(root.to_owned(), &f)],
        &session::history_busy(),
    )
}

fn sync(d: &Device, p: &Pair) {
    let rep = run(d, &p.carrier, &p.key);
    assert!(rep.errors.is_empty(), "{rep:?}");
}

fn edit_pair(p: &Pair) {
    enable(&p.a, &p.key);
    enable(&p.b, &p.key);
}

fn revisions(d: &Device, id: &str) -> history::History {
    d.select();
    history::history(&d.home, id).unwrap()
}
