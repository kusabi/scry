//! The names that the game was built with: read in the background once it is attached, and used for addresses such as
//! `Player.gold`. The table only gets what the user asks for.

use crate::lua::mono::CollectorSlot;
use crate::{Running, Session};
use scry_core::calls::{known_start, start_instead};
use scry_core::metadata::collector::Collector;
use scry_core::metadata::{CompiledCode, Fail, Framework, Holds, Metadata, is_unity, read};
use scry_core::scan::Progress;
use std::cell::RefCell;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// A class by its names, which stay the same when all is read again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClassKey {
    /// The file it is from.
    pub assembly: String,
    /// With its namespace.
    pub name: String,
    /// How many other types it is made for.
    pub generics: usize,
}

#[derive(Default)]
pub struct GameNames {
    /// What the game was built with, if that is something we know.
    pub framework: Option<Framework>,
    is_unity: bool,
    pub found: Option<Arc<Metadata>>,
    /// Why it cannot be read.
    pub error: Option<String>,
    /// Goes up when something else was found.
    pub revision: u64,
    running: Option<Running<Result<(Metadata, CompiledCode), Fail>>>,
    /// When reading began or ended the last time.
    tried: Option<Instant>,
    failures: u32,
    /// How often what is asked beside Scry crashed or hung, and whether that was said for what is found now.
    crashes: u32,
    is_lost: bool,
    /// Scry's code in the game, while the user has it there. Lua may hold on to the slot for as long as it asks.
    pub(crate) collector: CollectorSlot,
    /// The code that the game has made of its methods so far, as of a moment ago.
    pub compiled: Arc<CompiledCode>,
    /// What the game's table of it looked like then.
    stamp: Vec<(u64, u64, u64)>,
    /// Looking at it again, in the background.
    #[allow(clippy::type_complexity)]
    compiling: Option<Receiver<(Vec<(u64, u64, u64)>, CompiledCode)>>,
}

/// The game may still be loading, or load more all the time.
const AGAIN: Duration = Duration::from_secs(5);
/// Then it is up to the user: `Action::ReadMetadata`.
const MOST_FAILURES: u32 = 6;
/// A hang holds the session up each time, so it is given up on sooner.
const MOST_CRASHES: u32 = 3;

impl GameNames {
    /// Whether there is something to show: names, or why there are none.
    pub fn is_there(&self) -> bool {
        self.framework.is_some_and(Framework::is_readable)
    }

    pub fn has_collector(&self) -> bool {
        // Only held while it is being asked something.
        self.collector.try_lock().map_or(true, |slot| slot.is_some())
    }

    pub(crate) fn collector(&self) -> MutexGuard<'_, Option<Collector>> {
        self.collector.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when there was none.
    pub(crate) fn drop_collector(&mut self) -> bool {
        self.collector().take().is_some()
    }

    pub fn is_reading(&self) -> bool {
        self.running.is_some()
    }

    /// `Unity Mono`.
    pub fn title(&self) -> String {
        let name = self.framework.map_or("", Framework::name);
        if self.is_unity { format!("Unity {name}") } else { name.into() }
    }

    /// What to say instead of that a name is unknown, when it may be one of a class that Scry cannot read.
    pub(crate) fn cannot_know(&self, error: &str) -> Option<String> {
        let name = error.strip_prefix('\'')?.strip_suffix("' is unknown")?;
        let framework = self.framework.filter(|_| name.contains(['.', ':']))?;
        if !framework.is_readable() {
            let kind = framework.name();
            return Some(format!("\"{name}\" is unknown: Scry cannot read the class names of {kind} games yet"));
        }
        let why = self.error.as_ref().filter(|_| self.found.is_none())?;
        Some(format!("\"{name}\" is unknown: the class names of this game could not be read: {why}"))
    }

    /// Gives what crashed another chance.
    pub(crate) fn try_again(&mut self) {
        (self.failures, self.crashes) = (0, 0);
    }

    pub(crate) fn forget(&mut self) {
        let revision = self.revision + 1;
        if let Some(found) = &self.found {
            found.close();
        }
        // Dropping the old ones ends what still reads.
        *self = GameNames::default();
        self.revision = revision;
    }
}

impl Drop for GameNames {
    fn drop(&mut self) {
        if let Some(running) = &self.running {
            running.progress.cancel.store(true, Relaxed);
        }
    }
}

impl Session {
    /// Notices what the game was built with.
    pub(crate) fn find_metadata(&mut self) {
        let names = &mut self.metadata;
        names.framework = Framework::of(&self.modules);
        names.is_unity = is_unity(&self.modules);
        let Some(framework) = names.framework else { return };
        if framework.is_readable() {
            _ = self.read_metadata();
        } else {
            let title = names.title();
            self.say(format!("This game is made with {title}: Scry cannot read the names of its classes yet"), false);
        }
    }

    pub(crate) fn read_metadata(&mut self) -> Result<(), String> {
        let process = self.process()?;
        if !self.metadata.is_there() {
            return Err("this game has no names that can be read".into());
        }
        if self.metadata.is_reading() {
            return Ok(());
        }
        let progress = Arc::new(Progress::default());
        let (shared, modules) = (progress.clone(), self.modules.clone());
        let (send, result) = channel();
        self.metadata.running = Some(Running { result, progress });
        self.metadata.tried = Some(Instant::now());
        std::thread::spawn(move || {
            let found = read(&process, &modules, &shared);
            _ = send.send(found.map(|found| {
                let compiled = found.compiled(&*process);
                (found, compiled)
            }));
        });
        Ok(())
    }

    pub(crate) fn poll_metadata(&mut self) {
        let Some(running) = &self.metadata.running else { return };
        let result = match running.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(Fail::Unknown("it stopped unexpectedly".into())),
        };
        let title = self.metadata.title();
        let names = &mut self.metadata;
        names.running = None;
        names.tried = Some(Instant::now());
        match result {
            Ok((found, compiled)) => {
                // Looked at again at the next tick, as its stamp is not known yet.
                (names.compiled, names.stamp, names.compiling) = (Arc::new(compiled), Vec::new(), None);
                let count = found.classes.len();
                let is_first = names.found.replace(Arc::new(found)).is_none();
                names.is_lost = false;
                (names.error, names.failures) = (None, 0);
                names.revision += 1;
                self.names_revision += 1;
                if is_first {
                    self.say(format!("{title}: {count} classes, see Metadata"), false);
                }
            }
            Err(Fail::NotYet | Fail::Cancelled) => {}
            // What was found before is still right for what was loaded then.
            Err(Fail::Unknown(what)) => {
                names.failures += 1;
                if names.error.replace(what.clone()).as_ref() != Some(&what) {
                    self.say(format!("{title}: the class names could not be read: {what}"), true);
                }
            }
        }
    }

    /// Says once that what is asked about the names is gone, and why.
    fn notice_lost(&mut self) {
        let names = &mut self.metadata;
        let Some(why) = names.found.as_ref().filter(|_| !names.is_lost).and_then(|found| found.trouble()) else {
            return;
        };
        (names.is_lost, names.error, names.tried) = (true, Some(why.clone()), Some(Instant::now()));
        names.crashes += 1;
        let again = if names.crashes < MOST_CRASHES { "it is started again" } else { "Metadata can start it again" };
        let title = names.title();
        self.say(format!("{title}: {why}. Names have no addresses until {again}"), true);
    }

    /// Reads when the game has come far enough, and again when it has loaded more. Called every second.
    pub(crate) fn look_after_metadata(&mut self) {
        if self.metadata.framework.is_none() && self.process.is_some() {
            // It may be loaded after the program itself.
            return self.find_metadata();
        }
        self.notice_lost();
        self.look_after_compiled();
        let names = &self.metadata;
        let Some(process) = self.process.as_ref().filter(|_| names.is_there() && !names.is_reading()) else { return };
        let is_due = |after: Duration| names.tried.is_none_or(|at| at.elapsed() >= after);
        let is_wanted = match (&names.found, &names.error) {
            (_, Some(_)) => names.failures < MOST_FAILURES && names.crashes < MOST_CRASHES && is_due(AGAIN),
            (Some(found), None) => is_due(AGAIN) && found.is_outdated(&**process),
            (None, None) => is_due(Duration::from_secs(1)),
        };
        if is_wanted {
            _ = self.read_metadata();
        }
    }

    /// The game compiles methods as it comes to run them.
    fn look_after_compiled(&mut self) {
        let names = &mut self.metadata;
        // What was found stays, as nothing new can be asked.
        if names.found.as_ref().is_some_and(|found| found.trouble().is_some()) {
            return;
        }
        if let Some(compiling) = &names.compiling {
            match compiling.try_recv() {
                Ok((stamp, compiled)) => {
                    (names.stamp, names.compiled, names.compiling) = (stamp, Arc::new(compiled), None);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => names.compiling = None,
            }
        }
        let (Some(process), Some(found)) = (&self.process, &names.found) else { return };
        let stamp = found.compiled_stamp(&**process);
        if stamp != names.stamp {
            let (process, found) = (process.clone(), found.clone());
            let (send, result) = channel();
            names.compiling = Some(result);
            std::thread::spawn(move || _ = send.send((stamp, found.compiled(&*process))));
        }
    }

    /// Where the function around an address starts: the methods the game compiled first, then the unwind tables of a
    /// 64-bit program.
    pub fn function_start(&self, address: u64) -> Option<u64> {
        let process = self.process.as_ref()?;
        known_start(&**process, &self.modules, Some(&self.metadata.compiled), process.is_64, address)
    }

    /// Where a function that is said to start at `address` really starts, when that is not there.
    pub fn start_instead(&self, address: u64) -> Option<u64> {
        let process = self.process.as_ref()?;
        start_instead(&**process, &self.modules, Some(&self.metadata.compiled), process.is_64, address)
    }

    /// `Player:Update+1A`, for an address in the code that the game made of one of its methods.
    pub fn method_at(&self, address: u64) -> Option<String> {
        let found = self.metadata.found.as_ref()?;
        let method = self.metadata.compiled.at(address)?;
        let name = found.method_name(method.class, method.token)?;
        Some(match address - method.start {
            0 => name,
            offset => format!("{name}+{offset:X}"),
        })
    }

    /// Where `Class.staticField` is, or the code of `Class:Method`. `why`: what is wrong when the game has it, but there is no address.
    pub(crate) fn static_field(&self, name: &str, why: &RefCell<Option<String>>) -> Option<u64> {
        let found = self.metadata.found.as_ref()?;
        let field = found.find(&**self.process.as_ref()?, name);
        match field.or_else(|| found.find_method(&self.metadata.compiled, name))? {
            Ok(at) => Some(at),
            Err(e) => {
                why.replace(Some(e));
                None
            }
        }
    }

    pub(crate) fn add_class(&mut self, key: &ClassKey) -> Result<(), String> {
        let process = self.process()?;
        let found = self.metadata.found.clone().ok_or("the names of this game are not read yet")?;
        let class = found.class(&key.assembly, &key.name, key.generics).ok_or("the game has no such class any more")?;
        let name = &found.classes[class].name;
        let fields = found.plain_fields(&*process, class);
        if fields.is_empty() {
            return Err(format!("nothing is known about where the fields of {name} are: the game may not use it yet"));
        }
        if self.find_structure(name).is_some() {
            return Err(format!("there is a type called {name} already"));
        }
        let types: Vec<String> = self.table.structures().into_iter().map(|(_, name)| name).collect();
        let pointer_size = process.pointer_size();
        self.table.edit(|e| {
            let structure = e.add_structure(name);
            for (i, field) in fields.iter().enumerate() {
                let (kind, size) = match field.holds {
                    Holds::Number(number) => (number.name(), number.size()),
                    Holds::Pointer(_) => ("Pointer", pointer_size),
                    Holds::Bytes => {
                        let next = fields[i + 1..].iter().map(|f| f.offset).find(|at| *at > field.offset);
                        let room = next.map_or(pointer_size as i64, |next| next - field.offset);
                        ("Array of byte", room.clamp(1, 256) as usize)
                    }
                };
                let node = e.add_field(structure, field.offset, kind, size as u32, &field.name);
                if let Holds::Pointer(Some(to)) = field.holds
                    && let to = &found.classes[to].name
                    && (to == name || types.contains(to))
                {
                    e.set_attr(node, "ChildStruct", Some(to));
                }
            }
        });
        self.say(format!("Added {name} to the types of this table"), false);
        Ok(())
    }
}
