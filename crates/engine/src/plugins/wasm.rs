//! Plugins run isolated: their WebAssembly in a sandbox of its own (wasmi, metered with fuel and
//! held to a memory limit), reached only through the calls of `bayleaf_plugin_api::guest`. The only
//! ways out are reading and writing project files and HTTP requests to the hosts the project lists,
//! which [`Files`] allows as far as the person granted. Files go through the game's files (`bayleaf_core::files`), so a web game's plugins read
//! its pack.

use std::path::{Path, PathBuf};

use bayleaf_plugin_api::wire;
use serde_json::Value;
use wasmi::{Caller, Config, Engine, Extern, Instance as WasmInstance, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder};

use crate::confine::{Access, Confinement};

/// Most memory a plugin's sandbox may take.
const MEMORY_LIMIT: usize = 256 << 20;
/// Instructions one call may run before it is stopped.
const FUEL_PER_CALL: u64 = 4_000_000_000;
/// Largest answer, description or file read a call may carry.
const MAX_BYTES: usize = 64 << 20;
/// Largest request a plugin sends apart from its body: its method, address and headers.
const MAX_REQUEST_HEAD: usize = 1 << 20;

/// How a plugin may reach the project's files, isolated or built in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Files {
    /// Whether the person granted reading the project's files.
    pub granted: bool,
    /// Whether the person granted writing them.
    pub write: bool,
    /// The project folder.
    pub project: Option<PathBuf>,
    /// The folders an automation request may read and write, while one runs (what
    /// `Session::allowed` checks).
    pub confinement: Option<Confinement>,
    /// A file it may read whatever it was granted: the file its importer is importing.
    pub source: Option<String>,
    /// How it may reach the network in this call.
    pub net: super::net::Net,
    /// Where a command that is an undo step keeps each file it writes as it was before (`None`:
    /// there was none), the first time it writes it; `None` for a call that is no undo step.
    pub kept: Option<Kept>,
    /// The files plugins keep until the scene is saved (`super::held`), which reads see.
    pub held: super::held::Shared,
}

/// Files as they were before a command wrote them, each by its full path, for its undo step.
pub(crate) type Kept = std::sync::Arc<std::sync::Mutex<Vec<(PathBuf, Option<Vec<u8>>)>>>;

/// Extensions of files a plugin may not write: the project's own file.
const UNWRITABLE: [&str; 1] = ["bproject"];

impl Files {
    /// The full path of the project file `path` (from the project folder, `/` between folders),
    /// checked for `access` as the session checks a command's paths.
    fn full(&self, path: &str, access: Access) -> Result<PathBuf, String> {
        let project = self.project.as_deref().ok_or("there is no project open")?;
        if path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains(':') || path.split('/').any(|p| p == ".." || p == ".") {
            return Err(format!("{path:?} is not a path inside the project (from its folder, / between folders)"));
        }
        let full = path.split('/').fold(project.to_path_buf(), |at, part| at.join(part));
        match &self.confinement {
            Some(confinement) => confinement.check(&full, access),
            None => Ok(full),
        }
    }

    /// Reads the project file `path` (from the project folder, `/` between folders) when granted.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        if !self.granted && self.source.as_deref() != Some(path) {
            return Err("the plugin was not granted the project's files (Project Settings > Modules)".to_owned());
        }
        let full = self.full(path, Access::Read)?;
        if let Some(kept) = super::held::lock(&self.held).files.get(&full) {
            return kept.clone().ok_or_else(|| format!("cannot read {path}: it is not there (until the scene is saved)"));
        }
        let size = bayleaf_core::files::len(&full).map_err(|e| format!("cannot read {path}: {e}"))?;
        if size > MAX_BYTES as u64 {
            return Err(format!("{path} is larger than {} MB", MAX_BYTES >> 20));
        }
        bayleaf_core::files::read(&full).map_err(|e| format!("cannot read {path}: {e}"))
    }

    /// Writes `bytes` as the project file `path` (from the project folder, `/` between folders),
    /// making its folders, when granted. Never a hidden file or folder (the project's builds) or
    /// the project file.
    pub fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let full = self.writable(path, bytes)?;
        if super::held::lock(&self.held).files.contains_key(&full) {
            return Err(format!("{path} has changes kept until the scene is saved: keep it again, or save the scene first"));
        }
        if let Some(kept) = &self.kept {
            let mut kept = kept.lock().map_err(|_| format!("cannot keep {path} for undo"))?;
            if !kept.iter().any(|(p, _)| *p == full) {
                kept.push((full.clone(), before(path, &full)?));
            }
        }
        if let Some(parent) = full.parent() {
            bayleaf_core::files::create_dir_all(parent).map_err(|e| format!("cannot make the folder of {path}: {e}"))?;
        }
        bayleaf_core::files::write(&full, bytes).map_err(|e| format!("cannot write {path}: {e}"))
    }

    /// Keeps `bytes` as the project file `path` until the scene is saved (`super::held`), checked
    /// as [`Self::write`] checks; only while a command that changes the scene runs.
    pub fn keep(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let full = self.writable(path, bytes)?;
        let mut held = super::held::lock(&self.held);
        let was = held.files.get(&full).cloned();
        let total = held.bytes() - was.as_ref().and_then(Option::as_ref).map_or(0, Vec::len) + bytes.len();
        if total > super::held::MAX_KEPT_BYTES {
            return Err(format!(
                "{path}: plugins keep at most {} MB of files until the scene is saved; save the scene first",
                super::held::MAX_KEPT_BYTES >> 20
            ));
        }
        let first = held
            .before
            .as_ref()
            .ok_or("only a command that changes the scene, outside play mode, keeps files until the scene is saved")?
            .iter()
            .all(|(p, ..)| *p != full);
        if first {
            let before = match &was {
                Some(kept) => (kept.clone(), true),
                None => (before(path, &full)?, false),
            };
            if let Some(list) = held.before.as_mut() {
                list.push((full.clone(), before.0, before.1));
            }
        }
        // What its file held before it was first kept, to tell another program's writes.
        super::held::note_disk(&mut held, &full);
        held.files.insert(full, Some(bytes.to_vec()));
        Ok(())
    }

    /// The full path of the project file `path` when the plugin may write `bytes` there.
    fn writable(&self, path: &str, bytes: &[u8]) -> Result<PathBuf, String> {
        if !self.write {
            return Err("the plugin was not granted writing the project's files (Project Settings > Modules)".to_owned());
        }
        if path.split('/').any(|p| p.starts_with('.')) {
            return Err(format!("{path}: plugins do not write hidden files or folders"));
        }
        if path.rsplit_once('.').is_some_and(|(_, e)| UNWRITABLE.iter().any(|u| e.eq_ignore_ascii_case(u))) {
            return Err(format!("{path}: plugins do not write the project file"));
        }
        if bytes.len() > MAX_BYTES {
            return Err(format!("{path}: a plugin writes at most {} MB at once", MAX_BYTES >> 20));
        }
        let full = self.full(path, Access::Write)?;
        if bayleaf_core::files::is_dir(&full) {
            return Err(format!("{path} is a folder"));
        }
        Ok(full)
    }
}

/// The file at `full` (`path` in the project) as it is before a command writes it, for its undo
/// step: `None` when there is none. One too large to keep is refused, as its writing could not be
/// undone.
fn before(path: &str, full: &Path) -> Result<Option<Vec<u8>>, String> {
    if !bayleaf_core::files::is_file(full) {
        return Ok(None);
    }
    let size = bayleaf_core::files::len(full).map_err(|e| format!("cannot read {path}: {e}"))?;
    if size > MAX_BYTES as u64 {
        return Err(format!("{path} is larger than {} MB, so writing it could not be undone", MAX_BYTES >> 20));
    }
    bayleaf_core::files::read(full).map(Some).map_err(|e| format!("cannot read {path}: {e}"))
}

/// The sandbox's write_file (or keep_file, with `keep`): the path at `at` (`len` bytes) and the
/// bytes at `from` (`count`) in the plugin's memory; answers 0, or minus how long the reason it
/// failed is, which it takes with take_file.
fn file_call(mut caller: Caller<'_, State>, [at, len, from, count]: [i32; 4], keep: bool) -> i64 {
    let result = (|| -> Result<(), String> {
        let memory = memory_of(&caller).ok_or("no memory")?;
        let mut path = vec![0; usize::try_from(len).unwrap_or(0).min(4096)];
        memory.read(&caller, at as u32 as usize, &mut path).map_err(|_| "the path is outside its memory")?;
        let path = String::from_utf8(path).map_err(|_| "the path is not UTF-8")?;
        let count = usize::try_from(count).unwrap_or(0);
        if count > MAX_BYTES {
            return Err(format!("{path}: a plugin writes at most {} MB at once", MAX_BYTES >> 20));
        }
        let mut bytes = vec![0; count];
        memory.read(&caller, from as u32 as usize, &mut bytes).map_err(|_| "the bytes are outside its memory")?;
        if keep { caller.data().files.keep(&path, &bytes) } else { caller.data().files.write(&path, &bytes) }
    })();
    match result {
        Ok(()) => 0,
        Err(why) => {
            let why = why.into_bytes();
            let len = why.len() as i64;
            caller.data_mut().pending = why;
            -len.max(1)
        }
    }
}

struct State {
    limits: StoreLimits,
    files: Files,
    /// The bytes of the last file read (or why it failed), waiting for the plugin to take them.
    pending: Vec<u8>,
}

/// One plugin's sandbox.
pub(crate) struct Instance {
    store: Store<State>,
    instance: WasmInstance,
    memory: Memory,
    /// What the plugin says of itself (`Plugin::describe`).
    pub description: Value,
    /// The file it was loaded from and when that last changed.
    pub path: PathBuf,
    pub modified: Option<std::time::SystemTime>,
}

fn engine() -> Engine {
    let mut config = Config::default();
    config.consume_fuel(true);
    Engine::new(&config)
}

fn memory_of(caller: &Caller<'_, State>) -> Option<Memory> {
    caller.get_export("memory").and_then(Extern::into_memory)
}

impl Instance {
    /// Loads the plugin built at `path` and asks what it is.
    pub fn load(path: &Path, files: Files) -> Result<Self, String> {
        let modified = bayleaf_core::files::modified(path);
        let bytes = bayleaf_core::files::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut instance = Self::from_bytes(&bytes, files)?;
        instance.path = path.to_path_buf();
        instance.modified = modified;
        Ok(instance)
    }

    /// Loads a plugin from its bytes and asks what it is.
    pub fn from_bytes(bytes: &[u8], files: Files) -> Result<Self, String> {
        let engine = engine();
        let module = Module::new(&engine, bytes).map_err(|e| format!("it is not a WebAssembly module: {e}"))?;
        let mut linker: Linker<State> = Linker::new(&engine);
        linker
            .func_wrap("bayleaf_plugin", "read_file", |mut caller: Caller<'_, State>, at: i32, len: i32| -> i64 {
                let mut path = vec![0; usize::try_from(len).unwrap_or(0).min(4096)];
                let read = memory_of(&caller).ok_or("no memory").and_then(|m| m.read(&caller, at as u32 as usize, &mut path).map_err(|_| "outside memory"));
                let result = match read {
                    Ok(()) => String::from_utf8(path).map_err(|_| "the path is not UTF-8".to_owned()).and_then(|path| caller.data().files.read(&path)),
                    Err(e) => Err(e.to_owned()),
                };
                let (bytes, ok) = match result {
                    Ok(bytes) => (bytes, true),
                    Err(error) => (error.into_bytes(), false),
                };
                let len = bytes.len() as i64;
                caller.data_mut().pending = bytes;
                if ok { len } else { -len }
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("bayleaf_plugin", "take_file", |mut caller: Caller<'_, State>, into: i32| -> Result<(), wasmi::Error> {
                let pending = std::mem::take(&mut caller.data_mut().pending);
                let memory = memory_of(&caller).ok_or_else(|| wasmi::Error::new("the plugin has no memory"))?;
                memory.write(&mut caller, into as u32 as usize, &pending).map_err(|_| wasmi::Error::new("the plugin gave room outside its memory"))
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("bayleaf_plugin", "write_file", |caller: Caller<'_, State>, at: i32, len: i32, from: i32, count: i32| -> i64 {
                file_call(caller, [at, len, from, count], false)
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("bayleaf_plugin", "keep_file", |caller: Caller<'_, State>, at: i32, len: i32, from: i32, count: i32| -> i64 {
                file_call(caller, [at, len, from, count], true)
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("bayleaf_plugin", "fetch", |mut caller: Caller<'_, State>, at: i32, len: i32, from: i32, count: i32| -> i64 {
                let result = (|| -> Result<Vec<u8>, String> {
                    let memory = memory_of(&caller).ok_or("no memory")?;
                    let len = usize::try_from(len).unwrap_or(0);
                    if len > MAX_REQUEST_HEAD {
                        return Err(format!("a request's address and headers take at most {} KB", MAX_REQUEST_HEAD >> 10));
                    }
                    let mut head = vec![0; len];
                    memory.read(&caller, at as u32 as usize, &mut head).map_err(|_| "the request is outside its memory")?;
                    let count = usize::try_from(count).unwrap_or(0);
                    if count > bayleaf_plugin_api::net::MAX_SEND {
                        return Err(format!("a request sends at most {} MB", bayleaf_plugin_api::net::MAX_SEND >> 20));
                    }
                    let mut body = vec![0; count];
                    memory.read(&caller, from as u32 as usize, &mut body).map_err(|_| "the request's body is outside its memory")?;
                    let request = bayleaf_plugin_api::net::request_from(&head, body)?;
                    caller.data().files.net.fetch(&request).map(|answer| bayleaf_plugin_api::net::pack(&answer))
                })();
                let (bytes, ok) = match result {
                    Ok(bytes) => (bytes, true),
                    Err(why) => (why.into_bytes(), false),
                };
                let len = bytes.len() as i64;
                caller.data_mut().pending = bytes;
                if ok { len } else { -len.max(1) }
            })
            .map_err(|e| e.to_string())?;
        // What else it imports (the WebAssembly bindings a dependency brings, say) it may not use:
        // each stops the call that reaches it, saying which.
        for import in module.imports() {
            if import.module() == "bayleaf_plugin" {
                continue;
            }
            let wasmi::ExternType::Func(ty) = import.ty() else {
                return Err(format!("it imports {}.{}, which plugins cannot have", import.module(), import.name()));
            };
            let name = format!("{}.{}", import.module(), import.name());
            linker
                .func_new(import.module(), import.name(), ty.clone(), move |_, _, _| {
                    Err(wasmi::Error::new(format!("the plugin called {name}, which plugins cannot use")))
                })
                .map_err(|e| e.to_string())?;
        }
        let state = State { limits: StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).instances(1).build(), files, pending: Vec::new() };
        let mut store = Store::new(&engine, state);
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL_PER_CALL).map_err(|e| e.to_string())?;
        let instance = linker.instantiate_and_start(&mut store, &module).map_err(|e| format!("it does not start: {e}"))?;
        let memory = instance.get_export(&store, "memory").and_then(Extern::into_memory).ok_or("it exports no memory")?;
        let mut loaded = Self { store, instance, memory, description: Value::Null, path: PathBuf::new(), modified: None };
        let describe = loaded
            .instance
            .get_typed_func::<(), i64>(&loaded.store, "bayleaf_plugin_describe")
            .map_err(|_| "it has no bayleaf_plugin_describe: is it a plugin built with bayleaf_plugin_api::export!?")?;
        let packed = loaded.guest(|store| describe.call(store, ()))?;
        loaded.description = wire::decode(&loaded.read(packed)?)?;
        Ok(loaded)
    }

    /// Gives the files' reach again (the person changed what is granted).
    pub fn set_files(&mut self, files: Files) {
        self.store.data_mut().files = files;
    }

    /// Runs one guest call with a fresh allowance of fuel, saying how it failed.
    fn guest<T>(&mut self, call: impl FnOnce(&mut Store<State>) -> Result<T, wasmi::Error>) -> Result<T, String> {
        self.store.set_fuel(FUEL_PER_CALL).map_err(|e| e.to_string())?;
        call(&mut self.store).map_err(|e| match e.as_trap_code() {
            Some(wasmi::TrapCode::OutOfFuel) => format!("it ran longer than the limit of {FUEL_PER_CALL} instructions in one call"),
            _ => e.to_string(),
        })
    }

    /// The bytes an answer packed as `(place << 32) | length` points at.
    fn read(&self, packed: i64) -> Result<Vec<u8>, String> {
        let packed = packed as u64;
        let (at, len) = ((packed >> 32) as usize, (packed & 0xffff_ffff) as usize);
        if len > MAX_BYTES {
            return Err(format!("its answer of {len} bytes is larger than {} MB", MAX_BYTES >> 20));
        }
        let mut bytes = vec![0; len];
        self.memory.read(&self.store, at, &mut bytes).map_err(|_| "its answer is outside its memory".to_owned())?;
        Ok(bytes)
    }

    /// Makes the call `input` (see `bayleaf_plugin_api::guest`) and gives its answer.
    pub fn call(&mut self, input: &Value) -> Result<Value, String> {
        let bytes = wire::encode(input);
        let len = i32::try_from(bytes.len()).map_err(|_| "the call is too large".to_owned())?;
        let buffer = self.instance.get_typed_func::<i32, i32>(&self.store, "bayleaf_plugin_buffer").map_err(|_| "it has no bayleaf_plugin_buffer")?;
        let call = self.instance.get_typed_func::<i32, i64>(&self.store, "bayleaf_plugin_call").map_err(|_| "it has no bayleaf_plugin_call")?;
        let at = self.guest(|store| buffer.call(store, len))?;
        self.memory.write(&mut self.store, at as u32 as usize, &bytes).map_err(|_| "it gave room outside its memory".to_owned())?;
        let packed = self.guest(|store| call.call(store, len))?;
        wire::decode(&self.read(packed)?)
    }
}

#[cfg(test)]
mod tests {
    use super::{Files, Instance};

    #[test]
    fn a_module_that_is_not_a_plugin_is_refused_with_the_reason() {
        assert!(Instance::from_bytes(b"not wasm", Files::default()).is_err_and(|e| e.contains("not a WebAssembly module")));
        let empty = wat::parse_str("(module (memory (export \"memory\") 1))").unwrap();
        assert!(Instance::from_bytes(&empty, Files::default()).is_err_and(|e| e.contains("bayleaf_plugin_describe")));
        let no_memory = wat::parse_str("(module)").unwrap();
        assert!(Instance::from_bytes(&no_memory, Files::default()).is_err_and(|e| e.contains("memory")));
        let looping = wat::parse_str(
            r#"(module (memory (export "memory") 1)
                 (func (export "bayleaf_plugin_describe") (result i64) (loop $l (br $l)) (i64.const 0)))"#,
        )
        .unwrap();
        assert!(Instance::from_bytes(&looping, Files::default()).is_err_and(|e| e.contains("limit")), "a plugin that never stops is stopped");
    }

    #[test]
    fn files_are_read_only_when_granted_and_only_inside_the_project() {
        let dir = std::env::temp_dir().join(format!("bayleaf-plugin-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("data").join("a.json"), b"{}").unwrap();
        let mut files = Files { granted: false, project: Some(dir.clone()), ..Files::default() };
        assert!(files.read("data/a.json").is_err_and(|e| e.contains("not granted")));
        files.granted = true;
        assert_eq!(files.read("data/a.json").unwrap(), b"{}");
        for outside in ["../a.json", "/etc/passwd", "C:/Windows/win.ini", "data\\a.json", "data/../../x", ""] {
            assert!(files.read(outside).is_err(), "{outside}");
        }
        let elsewhere = std::env::temp_dir().join(format!("bayleaf-plugin-files-root-{}", std::process::id()));
        std::fs::create_dir_all(&elsewhere).unwrap();
        files.confinement = Some(crate::confine::Confinement::new(std::slice::from_ref(&elsewhere), std::slice::from_ref(&elsewhere)).unwrap());
        assert!(files.read("data/a.json").is_err(), "outside the folders an automation request may read");
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&elsewhere).ok();
    }

    #[test]
    fn files_are_written_only_when_granted_inside_the_project_and_the_folders_an_agent_may_write() {
        let dir = std::env::temp_dir().join(format!("bayleaf-plugin-writes-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let mut files = Files { project: Some(dir.clone()), ..Files::default() };
        assert!(files.write("made/a.json", b"{}").is_err_and(|e| e.contains("not granted")));
        files.write = true;
        files.write("made/a.json", b"{}").unwrap();
        assert_eq!(std::fs::read(dir.join("made").join("a.json")).unwrap(), b"{}", "its folders are made");
        assert!(files.read("made/a.json").is_err(), "writing is not reading");
        for refused in ["../a.json", "/etc/a", "C:/a", "made\\a.json", ".build/plugins/x.wasm", "made/.hidden", "Game.bproject", "made", ""] {
            assert!(files.write(refused, b"x").is_err(), "{refused}");
        }
        assert!(!dir.parent().unwrap().join("a.json").exists());
        // An agent's request writes only inside its write roots, whatever the plugin was granted.
        let elsewhere = std::env::temp_dir().join(format!("bayleaf-plugin-writes-root-{}", std::process::id()));
        std::fs::create_dir_all(&elsewhere).unwrap();
        files.confinement = Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&elsewhere)).unwrap());
        assert!(files.write("made/b.json", b"{}").is_err(), "outside the folders an automation request may write");
        assert!(!dir.join("made").join("b.json").exists());
        // The file an importer imports it reads, granted or not; no other.
        files.source = Some("made/a.json".to_owned());
        assert_eq!(files.read("made/a.json").unwrap(), b"{}");
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&elsewhere).ok();
    }
}
