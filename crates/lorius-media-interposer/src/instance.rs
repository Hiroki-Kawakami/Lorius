/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::audio::audio_of;
use crate::files::{self, DEFINITION_FILE};
use crate::lock::Lock;
use crate::seat::Seat;
use crate::sys::{self, Gpu, SharedMemory};
use crate::time::Clocks;
use crate::{
    AudioReader, AudioWriter, Clock, ClockId, Error, FlowDefinition, FlowId, FlowKind, FlowReader,
    FlowWriter, Result, Storage,
};

/// The writer lock is `<domain>/<id>.lock`, outside the flow directory: garbage collection
/// removes the directory, and opening a file inside a directory being removed fails with errors
/// other than "not found".
const WRITER_LOCK_SUFFIX: &str = ".lock";

/// Checking whether a flow is active and collecting garbage take the writer lock for a moment,
/// so a writer that finds it taken retries for this long before concluding another writer owns
/// the flow.
const WRITER_LOCK_PATIENCE: Duration = Duration::from_millis(100);
const WRITER_LOCK_RETRY: Duration = Duration::from_millis(1);

/// A domain: the directory under which processes share flows.
pub struct Instance {
    domain: PathBuf,
    pub(crate) gpu: Gpu,
    clocks: Clocks,
}

impl Instance {
    /// Creates the domain directory if it does not exist.
    pub fn new(domain: impl Into<PathBuf>) -> Result<Self> {
        let domain = domain.into();
        fs::create_dir_all(&domain)
            .map_err(Error::io(format!("create domain {}", domain.display())))?;
        Ok(Self {
            domain,
            gpu: Gpu::default(),
            clocks: Clocks::default(),
        })
    }

    /// Has readers opened from now on know `clock` as the one flows name `id`. Flows can be read
    /// without knowing their clock, but [`FlowReader::clock`] fails then. Panics for
    /// [`ClockId::Host`], which is always that of the system.
    pub fn with_clock(mut self, id: impl Into<ClockId>, clock: Arc<dyn Clock>) -> Self {
        self.clocks.set(id.into(), clock);
        self
    }

    pub fn domain(&self) -> &Path {
        &self.domain
    }

    /// Opens the flow if it exists with the same definition, and creates or replaces it
    /// otherwise; the flag is true when it was created or replaced. Either way the writer
    /// starts with an empty ring, and readers of an earlier writer have to open the flow again.
    /// Fails with [`Error::WriterExists`] while another writer owns the flow, after retrying
    /// for up to 100 ms.
    pub fn create_flow_writer(&self, definition: &FlowDefinition) -> Result<(FlowWriter, bool)> {
        definition.validate()?;
        if let (Storage::Gpu, FlowKind::Video(format)) = (definition.storage, &definition.kind)
            && !sys::Surface::can_share(format)
        {
            return Err(Error::Unsupported(
                "a gpu flow of this pixel format with an odd width or height",
            ));
        }
        if let FlowKind::Audio(_) = definition.kind {
            return Err(Error::Unsupported("writing audio as grains"));
        }
        let (dir, lock, created) = self.own(definition)?;
        let writer = FlowWriter::start(definition.clone(), dir, lock, &self.gpu)?;
        Ok((writer, created))
    }

    /// As [`create_flow_writer`](Self::create_flow_writer), for an audio flow.
    pub fn create_audio_writer(&self, definition: &FlowDefinition) -> Result<(AudioWriter, bool)> {
        definition.validate()?;
        audio_of(definition)?;
        let (dir, lock, created) = self.own(definition)?;
        let writer = AudioWriter::start(definition.clone(), dir, lock)?;
        Ok((writer, created))
    }

    /// Takes the writer lock of a flow and has its directory hold the definition. The flag tells
    /// whether that is new.
    fn own(&self, definition: &FlowDefinition) -> Result<(PathBuf, Lock, bool)> {
        let lock = lock_writer(&self.writer_lock_path(&definition.id), &definition.id)?;
        let dir = self.flow_dir(&definition.id);
        fs::create_dir_all(&dir).map_err(Error::io(format!("create {}", dir.display())))?;
        let path = dir.join(DEFINITION_FILE);
        let existing = fs::read_to_string(&path)
            .ok()
            .and_then(|json| FlowDefinition::from_json(&json).ok());
        let created = existing.as_ref() != Some(definition);
        if created {
            files::write_atomically(&path, &definition.to_json())?;
        }
        Ok((dir, lock, created))
    }

    /// Fails with [`Error::FlowInactive`] while no writer owns the flow.
    pub fn create_flow_reader(&self, id: &FlowId) -> Result<FlowReader> {
        let definition = self.flow_definition(id)?;
        if let FlowKind::Audio(_) = definition.kind {
            return Err(Error::Unsupported("reading audio as grains"));
        }
        let clock = self.clocks.get(definition.clock.as_ref());
        let (seat, shm_name) = self.take_seat(&definition)?;
        FlowReader::open(definition, seat, &shm_name, &self.gpu, clock)
    }

    /// As [`create_flow_reader`](Self::create_flow_reader), for an audio flow.
    pub fn create_audio_reader(&self, id: &FlowId) -> Result<AudioReader> {
        let definition = self.flow_definition(id)?;
        audio_of(&definition)?;
        let clock = self.clocks.get(definition.clock.as_ref());
        let (seat, _) = self.take_seat(&definition)?;
        AudioReader::open(definition, seat, clock)
    }

    /// The other value is the name of the writer's shared memory.
    fn take_seat(&self, definition: &FlowDefinition) -> Result<(Seat, String)> {
        let id = &definition.id;
        let dir = self.flow_dir(id);
        let shm_name =
            files::read_shm_name(&dir)?.ok_or_else(|| Error::FlowInactive(id.clone()))?;
        let seat = Seat::take(definition, &dir, &shm_name, &self.writer_lock_path(id))?;
        Ok((seat, shm_name))
    }

    pub fn flow_definition(&self, id: &FlowId) -> Result<FlowDefinition> {
        let path = self.flow_dir(id).join(DEFINITION_FILE);
        match fs::read_to_string(&path) {
            Ok(json) => FlowDefinition::from_json(&json),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Error::FlowNotFound(id.clone())),
            Err(e) => Err(Error::io(format!("read {}", path.display()))(e)),
        }
    }

    pub fn is_flow_active(&self, id: &FlowId) -> Result<bool> {
        if !self.flow_dir(id).is_dir() {
            return Err(Error::FlowNotFound(id.clone()));
        }
        let path = self.writer_lock_path(id);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(Error::io(format!("open {}", path.display()))(e)),
        };
        match Lock::try_shared(file) {
            Ok(_) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(e)) => Err(Error::io(format!("lock {}", path.display()))(e)),
        }
    }

    /// Removes every flow that no writer owns. Entries that are not flows are left alone.
    pub fn garbage_collect_flows(&self) -> Result<()> {
        let entries = fs::read_dir(&self.domain)
            .map_err(Error::io(format!("read domain {}", self.domain.display())))?;
        let mut ids = BTreeSet::new();
        for entry in entries {
            let entry =
                entry.map_err(Error::io(format!("read domain {}", self.domain.display())))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let id = name.strip_suffix(WRITER_LOCK_SUFFIX).unwrap_or(name);
            if let Ok(id) = id.parse::<FlowId>() {
                ids.insert(id);
            }
        }
        for id in ids {
            let path = self.writer_lock_path(&id);
            let lock = match Lock::try_exclusive(open_lock(&path)?) {
                Ok(lock) => lock,
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(e)) => {
                    return Err(Error::io(format!("lock {}", path.display()))(e));
                }
            };
            if !sys::is_file_at(lock.file(), &path)
                .map_err(Error::io(format!("stat {}", path.display())))?
            {
                continue;
            }
            let dir = self.flow_dir(&id);
            if let Some(shm_name) = files::read_shm_name(&dir)? {
                SharedMemory::unlink(&shm_name)
                    .map_err(Error::io(format!("remove shared memory {shm_name}")))?;
            }
            match fs::remove_dir_all(&dir) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(Error::io(format!("remove {}", dir.display()))(e)),
            }
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(Error::io(format!("remove {}", path.display()))(e)),
            }
        }
        Ok(())
    }

    fn flow_dir(&self, id: &FlowId) -> PathBuf {
        self.domain.join(id.as_str())
    }

    fn writer_lock_path(&self, id: &FlowId) -> PathBuf {
        self.domain.join(format!("{id}{WRITER_LOCK_SUFFIX}"))
    }
}

/// Garbage collection unlinks the lock file while holding it, so a lock taken on a file that is
/// no longer at `path` is retried.
fn lock_writer(path: &Path, id: &FlowId) -> Result<Lock> {
    let deadline = Instant::now() + WRITER_LOCK_PATIENCE;
    loop {
        match Lock::try_exclusive(open_lock(path)?) {
            Ok(lock) => {
                if sys::is_file_at(lock.file(), path)
                    .map_err(Error::io(format!("stat {}", path.display())))?
                {
                    return Ok(lock);
                }
            }
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(WRITER_LOCK_RETRY);
            }
            Err(TryLockError::WouldBlock) => return Err(Error::WriterExists(id.clone())),
            Err(TryLockError::Error(e)) => {
                return Err(Error::io(format!("lock {}", path.display()))(e));
            }
        }
    }
}

fn open_lock(path: &Path) -> Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(Error::io(format!("open {}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IndexMode;

    struct TempDomain(PathBuf);

    impl TempDomain {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("media-interposer-test-{}", FlowId::random())))
        }
    }

    impl Drop for TempDomain {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn definition() -> FlowDefinition {
        FlowDefinition {
            id: FlowId::random(),
            kind: FlowKind::Data { grain_size: 64 },
            storage: Storage::Host,
            max_hold: 2,
            history: 0,
            index: IndexMode::Sequential,
            clock: None,
            grain_rate: None,
        }
    }

    #[test]
    fn reopening_keeps_a_flow_with_the_same_definition() {
        let domain = TempDomain::new();
        let instance = Instance::new(&domain.0).unwrap();
        let mut d = definition();

        let (writer, created) = instance.create_flow_writer(&d).unwrap();
        assert!(created);
        drop(writer);
        let (writer, created) = instance.create_flow_writer(&d).unwrap();
        assert!(!created);
        drop(writer);

        d.max_hold = 3;
        let (_writer, created) = instance.create_flow_writer(&d).unwrap();
        assert!(created);
        assert_eq!(instance.flow_definition(&d.id).unwrap(), d);
    }

    #[test]
    fn a_flow_has_one_writer() {
        let domain = TempDomain::new();
        let instance = Instance::new(&domain.0).unwrap();
        let d = definition();

        let (writer, _) = instance.create_flow_writer(&d).unwrap();
        assert!(matches!(
            instance.create_flow_writer(&d),
            Err(Error::WriterExists(_))
        ));
        drop(writer);
        assert!(instance.create_flow_writer(&d).is_ok());
    }

    #[test]
    fn activity_follows_the_writer() {
        let domain = TempDomain::new();
        let instance = Instance::new(&domain.0).unwrap();
        let d = definition();

        assert!(matches!(
            instance.is_flow_active(&d.id),
            Err(Error::FlowNotFound(_))
        ));
        assert!(matches!(
            instance.flow_definition(&d.id),
            Err(Error::FlowNotFound(_))
        ));
        let (writer, _) = instance.create_flow_writer(&d).unwrap();
        assert!(instance.is_flow_active(&d.id).unwrap());
        drop(writer);
        assert!(!instance.is_flow_active(&d.id).unwrap());
    }

    #[test]
    fn garbage_collection_removes_only_inactive_flows() {
        let domain = TempDomain::new();
        let instance = Instance::new(&domain.0).unwrap();
        let active = definition();
        let inactive = definition();
        let other = domain.0.join("not-a-flow");
        fs::create_dir(&other).unwrap();

        let (_writer, _) = instance.create_flow_writer(&active).unwrap();
        drop(instance.create_flow_writer(&inactive).unwrap());
        instance.garbage_collect_flows().unwrap();

        assert!(instance.is_flow_active(&active.id).unwrap());
        assert!(matches!(
            instance.flow_definition(&inactive.id),
            Err(Error::FlowNotFound(_))
        ));
        assert!(!domain.0.join(format!("{}.lock", inactive.id)).exists());
        assert!(other.is_dir());
    }

    #[test]
    fn a_writer_survives_concurrent_garbage_collection() {
        let domain = TempDomain::new();
        let instance = Instance::new(&domain.0).unwrap();
        let collector = Instance::new(&domain.0).unwrap();
        let d = definition();

        let collecting = thread::spawn(move || {
            for _ in 0..200 {
                collector.garbage_collect_flows().unwrap();
            }
        });
        for _ in 0..200 {
            let (writer, _) = instance.create_flow_writer(&d).unwrap();
            assert!(instance.is_flow_active(&d.id).unwrap());
            assert_eq!(instance.flow_definition(&d.id).unwrap(), d);
            drop(writer);
        }
        collecting.join().unwrap();
    }
}
