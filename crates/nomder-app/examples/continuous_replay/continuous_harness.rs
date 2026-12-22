//! Optional private synthetic harness. Not linked into the production application.
use crate::workspace::{
    State,
    continuous::PlanStatus,
    continuous_viewport::{Aim, Publication, Request},
};
use rune::{PresentedOutcome, Tx};
use rune_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

thread_local! { static CONTROL: RefCell<Option<Control>> = RefCell::new(Control::open()); }

struct Held {
    token: String,
    event: Publication,
}

struct Control {
    path: PathBuf,
    once: BTreeSet<&'static str>,
    held: Vec<Held>,
    serial: u64,
    presented: u64,
    requested: Option<Value>,
    last_seek: Option<String>,
    last_discarded: Option<String>,
}

fn read(path: &Path) -> Option<Value> {
    let info = fs::symlink_metadata(path).ok()?;
    if !info.is_file() || info.len() > 4096 {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(4097)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    rune_json::parse_owned(std::str::from_utf8(&bytes).ok()?).ok()
}

fn safe_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Control {
    fn open() -> Option<Self> {
        let path = PathBuf::from(std::env::var_os("NOMDER_CONTINUOUS_TEST_CONTROL")?);
        if !path.is_absolute() {
            return None;
        }
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_dir() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return None;
            }
        }
        let arm = read(&path.join("arm.json"))?;
        if arm.get("version")?.as_u64()? != 1 {
            return None;
        }
        let mut once = BTreeSet::new();
        for name in arm.get("hold_once")?.as_array()? {
            once.insert(match name.as_str()? {
                "publish-plan" => "publish-plan",
                "publish-anchor" => "publish-anchor",
                _ => return None,
            });
        }
        Some(Self {
            path,
            once,
            held: Vec::new(),
            serial: 0,
            presented: 0,
            requested: None,
            last_seek: None,
            last_discarded: None,
        })
    }

    fn write(&self, name: &str, value: &Value) {
        let tmp = self
            .path
            .join(format!(".{name}.app-{}.tmp", std::process::id()));
        let dest = self.path.join(name);
        let result = (|| {
            let mut writer = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
            writer.write_all(
                rune_json::to_string(value)
                    .map_err(|err| std::io::Error::other(err.to_string()))?
                    .as_bytes(),
            )?;
            drop(writer);
            fs::rename(&tmp, dest)
        })();
        if let Err(err) = result {
            eprintln!("continuous test control: {err}");
        }
    }

    fn seek(&self) -> Option<(String, u64)> {
        for entry in fs::read_dir(&self.path)
            .ok()?
            .filter_map(Result::ok)
            .take(48)
        {
            let name = entry.file_name();
            let Some(token) = name
                .to_str()
                .and_then(|n| n.strip_prefix("seek-"))
                .and_then(|n| n.strip_suffix(".json"))
                .filter(|token| safe_token(token))
            else {
                continue;
            };
            let Some(record) = read(&entry.path()) else {
                continue;
            };
            let Some(byte) = record.get("source_byte").and_then(Value::as_u64) else {
                continue;
            };
            if record.get("ticket").and_then(Value::as_str) != Some(token) {
                continue;
            }
            let token = token.to_owned();
            fs::remove_file(entry.path()).ok()?;
            return Some((token, byte));
        }
        None
    }

    fn release(&mut self) -> Vec<(Held, bool)> {
        let mut ready = Vec::new();
        let mut i = 0;
        while i < self.held.len() {
            let token = &self.held[i].token;
            let path = self.path.join(format!("release-{token}.json"));
            let flag = read(&path).and_then(|record| {
                (record.get("ticket")?.as_str()? == token).then(|| {
                    record
                        .get("deliver_superseded")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                })
            });
            if let Some(flag) = flag {
                if fs::remove_file(path).is_ok() {
                    ready.push((self.held.remove(i), flag));
                    continue;
                }
            }
            i += 1;
        }
        ready
    }

    fn snapshot(&self, state: &State) -> Option<Value> {
        let d = state.active_doc()?;
        let r = d.large.as_ref()?;
        let semantic = r.continuous.as_ref()?;
        let screen = semantic.engine.screen.as_ref();
        let mut obj = json!({
            "epoch":semantic.epoch,
            "mode": if screen.is_some() { "continuous" } else { "paged" },
            "status": match (&semantic.status, screen) {
                (_, Some(_)) => "active",
                (PlanStatus::Planning, _) => "planning",
                (PlanStatus::Indexed(_), _) => "ready",
                (_, _) => "compatibility"
            },
            "source_byte":screen.map(|s| s.anchor.byte).unwrap_or(r.pages[r.current].start),
            "viewport_offset":screen.map(|s| s.viewport_offset).unwrap_or(0.),
            "last_seek":self.last_seek.as_deref(),
            "last_discarded":self.last_discarded.as_deref(),
        });
        if let Some(screen) = screen
            && let Some(query) = &screen.find_query
            && state.find_open && state.query.text.as_str() == query.as_str()
            && r.is_continuous_find_cursor(query, screen.anchor.byte)
            && let Some(span) = &screen.anchor.mark
        {
            let start = screen.anchor.byte;
            obj["visible_find"] = json!({
                "start": start,
                "end": start + (span.end - span.start) as u64,
                "mark_key":crate::workspace::continuous_viewport::FIND_MARK,
            });
        }
        obj["bookmark_pending"] = json!(d.reading_position.resume_continuous);
        if let Some(anchor) = d.reading_position.continuous
            && screen.is_some()
        {
            obj["reading_anchor"] = json!({
                "kind": "actual-visible-unit",
                "byte": anchor.byte(),
                "local_offset": anchor.local_offset(),
            });
        }
        if let PlanStatus::Compatibility(why) = semantic.status {
            obj["reason"] = json!(format!("{why:?}").to_ascii_lowercase());
        }
        Some(obj)
    }
}

pub(crate) fn enabled() -> bool {
    CONTROL.with_borrow(Option::is_some)
}

pub(crate) fn capture(event: Publication) -> Option<Publication> {
    CONTROL.with_borrow_mut(|control| {
        let Some(c) = control else { return Some(event) };
        let (phase, at) = match &event {
            Publication::Plan { .. } => ("publish-plan", None),
            Publication::Read { request, .. } => match request.aim.byte() {
                Some(byte) => ("publish-anchor", Some(byte)),
                None => return Some(event),
            },
        };
        if !c.once.remove(phase) {
            return Some(event);
        }
        c.serial += 1;
        let token = format!("result-{}", c.serial);
        let mut record = json!({"phase":phase,"ticket":token.as_str(),"epoch":event.epoch()});
        if let Some(at) = at {
            record["source_byte"] = json!(at)
        }
        c.write(&format!("arrived-{phase}.json"), &record);
        c.held.push(Held { token, event });
        None
    })
}

pub(crate) fn applied(request: &Request) {
    if let Aim::Seek {
        observer: Some(ticket),
        ..
    } = &request.aim
    {
        CONTROL.with_borrow_mut(|c| {
            if let Some(c) = c {
                c.last_seek = Some(ticket.clone());
            }
        });
    }
}

pub(crate) fn service(s: &mut State, tx: &mut Tx) {
    let Some((released, seek)) =
        CONTROL.with_borrow_mut(|c| c.as_mut().map(|c| (c.release(), c.seek())))
    else {
        return;
    };
    for (held, deliver_superseded) in released {
        let active_epoch = s
            .active_doc()
            .and_then(|d| d.large.as_ref())
            .and_then(|r| r.continuous.as_ref())
            .map(|r| r.epoch);
        let wrong = active_epoch != Some(held.event.epoch());
        if wrong && !deliver_superseded {
            continue;
        }
        // Deliberately deliver a previously queued old completion through
        // the exact same UI receiver. Normal generation validation still runs.
        let accepted = s.publish_continuous(held.event, tx);
        if wrong && !accepted {
            CONTROL.with_borrow_mut(|c| {
                if let Some(c) = c {
                    c.last_discarded = Some(held.token);
                }
            });
        }
    }
    if let Some((token, source_byte)) = seek {
        s.seek_continuous(source_byte, Some(token), tx);
    }

    let changed = CONTROL.with_borrow_mut(|c| {
        let Some(c) = c else { return false };
        let snapshot = c.snapshot(s);
        if snapshot.is_none() || c.requested == snapshot {
            return false;
        }
        c.requested = snapshot;
        true
    });
    if changed {
        tx.after_presented(|s: &mut State, outcome, tx| {
            tx.live_only();
            CONTROL.with_borrow_mut(|c| {
                let Some(c) = c else { return };
                if !matches!(outcome, PresentedOutcome::Presented(_)) {
                    c.requested = None;
                    return;
                }
                if let Some(mut snapshot) = c.snapshot(s) {
                    c.presented += 1;
                    snapshot["frame"] = json!(c.presented);
                    c.write("state.json", &snapshot);
                }
            });
        });
    }
    tx.wake_after(Duration::from_millis(25));
}
