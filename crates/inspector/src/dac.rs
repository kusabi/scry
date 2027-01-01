//! Microsoft's own reader of a running .NET program: `mscordaccore.dll` (Core) or `mscordacwks.dll` (Framework), which
//! lies beside the runtime and is what debuggers use.
//!
//! The interfaces are `ISOSDacInterface` and its like, from `sospriv.idl` of dotnet/runtime: what is called here is the
//! place of a method in that list. Its answers are read as 64-bit words, by the layout in `dacprivate.h`, which is the
//! same for both bitnesses.
//!
//! Its addresses are 64 bits wide also in a 32-bit program, where the upper half has to repeat the top bit: `wide` makes
//! one for it, and `narrow` takes one from it.

use crate::trust;
use scry_inspector::{Class, Field, Module};
use std::ffi::c_void;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
use windows_sys::core::GUID;

const OK: i32 = 0;
const NOT_DONE: i32 = 0x8000_4001_u32 as i32;
const NO_INTERFACE: i32 = 0x8000_4002_u32 as i32;
const FAILED: i32 = 0x8000_4005_u32 as i32;

const UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const DATA_TARGET: GUID = GUID::from_u128(0x3e11ccee_d08b_43e5_af01_32717a64da03);
const SOS: GUID = GUID::from_u128(0x436f00f2_b42a_4b9f_870c_e73db66ae930);
const SOS14: GUID = GUID::from_u128(0x9aa22aca_6dc6_4a0c_b4e0_70d2416b9837);
const PROCESS: GUID = GUID::from_u128(0x5c552ab6_fc09_4cb3_8e36_22fa03c798b7);

#[cfg(target_pointer_width = "64")]
const MACHINE: u32 = 0x8664;
#[cfg(target_pointer_width = "32")]
const MACHINE: u32 = 0x14c;

/// Lists longer than these are a mistake.
const MOST_LISTED: usize = 4096;
const MOST_FIELDS: usize = 100_000;

fn wide(address: u64) -> u64 {
    address as usize as isize as i64 as u64
}

fn narrow(address: u64) -> u64 {
    address as usize as u64
}

/// `ICLRDataTarget`: how the reader gets at the program.
#[repr(C)]
struct Target {
    table: &'static TargetTable,
    process: HANDLE,
    modules: Vec<(String, u64)>,
}

impl Target {
    /// How much of it could be read, from the start on.
    fn read(&self, at: u64, buffer: &mut [u8]) -> usize {
        let one = |at: u64, part: &mut [u8]| {
            let mut done = 0;
            // SAFETY: The part is writable memory of that length, and the handle is open.
            let read = unsafe {
                ReadProcessMemory(self.process, at as usize as _, part.as_mut_ptr().cast(), part.len(), &mut done)
            };
            read != 0 && done == part.len()
        };
        if one(at, buffer) {
            return buffer.len();
        }
        // As far as it goes, page by page.
        let mut got = 0;
        while got < buffer.len() {
            let here = at.wrapping_add(got as u64);
            let len = (0x1000 - (here & 0xfff) as usize).min(buffer.len() - got);
            if !one(here, &mut buffer[got..got + len]) {
                break;
            }
            got += len;
        }
        got
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: It was opened for this and is closed once.
        unsafe { CloseHandle(self.process) };
    }
}

#[repr(C)]
struct TargetTable {
    query: unsafe extern "system" fn(*const Target, *const GUID, *mut *const c_void) -> i32,
    add: unsafe extern "system" fn(*const Target) -> u32,
    release: unsafe extern "system" fn(*const Target) -> u32,
    machine: unsafe extern "system" fn(*const Target, *mut u32) -> i32,
    pointer_size: unsafe extern "system" fn(*const Target, *mut u32) -> i32,
    image_base: unsafe extern "system" fn(*const Target, *const u16, *mut u64) -> i32,
    read: unsafe extern "system" fn(*const Target, u64, *mut u8, u32, *mut u32) -> i32,
    write: unsafe extern "system" fn(*const Target, u64, *const u8, u32, *mut u32) -> i32,
    get_tls: unsafe extern "system" fn(*const Target, u32, u32, *mut u64) -> i32,
    set_tls: unsafe extern "system" fn(*const Target, u32, u32, u64) -> i32,
    thread: unsafe extern "system" fn(*const Target, *mut u32) -> i32,
    get_context: unsafe extern "system" fn(*const Target, u32, u32, u32, *mut u8) -> i32,
    set_context: unsafe extern "system" fn(*const Target, u32, u32, *const u8) -> i32,
    request: unsafe extern "system" fn(*const Target, u32, u32, *const u8, u32, *mut u8) -> i32,
}

static TARGET: TargetTable = TargetTable {
    query,
    add: count,
    release: count,
    machine,
    pointer_size,
    image_base,
    read,
    write,
    get_tls,
    set_tls,
    thread,
    get_context,
    set_context,
    request,
};

// SAFETY of these: the reader calls them with the target it was given, and with pointers as `ICLRDataTarget` says.
unsafe extern "system" fn query(this: *const Target, id: *const GUID, out: *mut *const c_void) -> i32 {
    // SAFETY: See above.
    unsafe {
        let is = |other: GUID| {
            let id = &*id;
            (id.data1, id.data2, id.data3, id.data4) == (other.data1, other.data2, other.data3, other.data4)
        };
        let found = is(UNKNOWN) || is(DATA_TARGET);
        *out = if found { this.cast() } else { std::ptr::null() };
        if found { OK } else { NO_INTERFACE }
    }
}
// It lives as long as `Dac`, which lets go of the reader first.
unsafe extern "system" fn count(_: *const Target) -> u32 {
    1
}
unsafe extern "system" fn machine(_: *const Target, out: *mut u32) -> i32 {
    // SAFETY: See above.
    unsafe { *out = MACHINE };
    OK
}
unsafe extern "system" fn pointer_size(_: *const Target, out: *mut u32) -> i32 {
    // SAFETY: See above.
    unsafe { *out = size_of::<usize>() as u32 };
    OK
}
unsafe extern "system" fn image_base(this: *const Target, path: *const u16, out: *mut u64) -> i32 {
    // SAFETY: See above. The path ends with a zero.
    unsafe {
        let len = (0..1024).take_while(|i| *path.add(*i) != 0).count();
        let path = String::from_utf16_lossy(std::slice::from_raw_parts(path, len));
        let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
        match (*this).modules.iter().find(|m| m.0.eq_ignore_ascii_case(name)) {
            Some(module) => {
                *out = wide(module.1);
                OK
            }
            None => FAILED,
        }
    }
}
unsafe extern "system" fn read(this: *const Target, at: u64, to: *mut u8, size: u32, done: *mut u32) -> i32 {
    // SAFETY: See above. `to` has room for `size` bytes.
    unsafe {
        let buffer = std::slice::from_raw_parts_mut(to, size as usize);
        let got = (*this).read(narrow(at), buffer);
        if !done.is_null() {
            *done = got as u32;
        }
        if got > 0 || size == 0 { OK } else { FAILED }
    }
}
// Nothing is ever written.
unsafe extern "system" fn write(_: *const Target, _: u64, _: *const u8, _: u32, _: *mut u32) -> i32 {
    NOT_DONE
}
unsafe extern "system" fn get_tls(_: *const Target, _: u32, _: u32, _: *mut u64) -> i32 {
    NOT_DONE
}
unsafe extern "system" fn set_tls(_: *const Target, _: u32, _: u32, _: u64) -> i32 {
    NOT_DONE
}
unsafe extern "system" fn thread(_: *const Target, _: *mut u32) -> i32 {
    NOT_DONE
}
unsafe extern "system" fn get_context(_: *const Target, _: u32, _: u32, _: u32, _: *mut u8) -> i32 {
    NOT_DONE
}
unsafe extern "system" fn set_context(_: *const Target, _: u32, _: u32, _: *const u8) -> i32 {
    NOT_DONE
}
unsafe extern "system" fn request(_: *const Target, _: u32, _: u32, _: *const u8, _: u32, _: *mut u8) -> i32 {
    NOT_DONE
}

/// A COM object of the reader, released when dropped.
struct Com(*mut *const usize);

impl Com {
    /// The method at this place in its table, counting the three of every COM object.
    ///
    /// # Safety
    /// `T` has to be the type of that method.
    unsafe fn method<T: Copy>(&self, place: usize) -> T {
        // SAFETY: The object begins with the pointer to its table of methods.
        unsafe { std::mem::transmute_copy(&*(*self.0).add(place)) }
    }

    fn this(&self) -> *mut c_void {
        self.0.cast()
    }

    fn query(&self, id: &GUID) -> Option<Com> {
        type Query = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
        let mut out = std::ptr::null_mut();
        // SAFETY: The first method of every COM object.
        let found = unsafe { self.method::<Query>(0)(self.this(), id, &mut out) };
        (found == OK && !out.is_null()).then(|| Com(out.cast()))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;
        // SAFETY: The third method of every COM object.
        unsafe { self.method::<Release>(2)(self.this()) };
    }
}

pub struct Dac {
    // In this order: what uses the target goes first.
    sos: Com,
    sos14: Option<Com>,
    process: Com,
    target: Box<Target>,
}

impl Dac {
    pub fn open(pid: u32, runtime: &str, modules: Vec<(String, u64)>) -> Result<Dac, String> {
        let runtime = Path::new(runtime);
        let is_core = runtime.file_name().is_some_and(|name| name.eq_ignore_ascii_case("coreclr.dll"));
        let path = runtime.with_file_name(if is_core { "mscordaccore.dll" } else { "mscordacwks.dll" });
        let create = trust::load(&path)?;
        // SAFETY: Only reading and asking.
        let process = unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(format!("the program cannot be opened: {}", std::io::Error::last_os_error()));
        }
        let target = Box::new(Target { table: &TARGET, process, modules });
        let data: *const Target = &*target;
        let mut out = std::ptr::null_mut();
        // SAFETY: The target outlives what is made with it.
        let made = unsafe { create(&PROCESS, data.cast(), &mut out) };
        let process = (made == OK && !out.is_null()).then(|| Com(out.cast()));
        let found = process.and_then(|p| Some((p.query(&SOS)?, p)));
        let shown = path.display();
        let (sos, process) = found.ok_or_else(|| format!("{shown} does not work with this program's runtime"))?;
        let sos14 = sos.query(&SOS14);
        Ok(Dac { sos, sos14, process, target })
    }

    /// What it has read of the program.
    pub fn forget(&self) {
        type Flush = unsafe extern "system" fn(*mut c_void) -> i32;
        // SAFETY: `IXCLRDataProcess::Flush`.
        unsafe { self.process.method::<Flush>(3)(self.process.this()) };
    }

    /// A method that takes an address and fills a struct.
    fn about<const N: usize>(&self, place: usize, of: u64) -> Option<[u64; N]> {
        type About = unsafe extern "system" fn(*mut c_void, u64, *mut u64) -> i32;
        let mut out = [0; N];
        // SAFETY: Each place this is used with is such a method, and `N` words hold its struct.
        let found = unsafe { self.sos.method::<About>(place)(self.sos.this(), wide(of), out.as_mut_ptr()) };
        (found == OK).then_some(out)
    }

    /// `GetMethodTableData`: [1] the module, [3] the parent, [6] the line in the file.
    fn method_table(&self, at: u64) -> Option<[u64; 16]> {
        self.about(37, at)
    }

    /// The domains: those of the program, and on the Framework the one that they share.
    fn domains(&self) -> Option<Vec<u64>> {
        type Store = unsafe extern "system" fn(*mut c_void, *mut u64) -> i32;
        type List = unsafe extern "system" fn(*mut c_void, u32, *mut u64, *mut u32) -> i32;
        let mut store = [0u64; 4];
        // SAFETY: `GetAppDomainStoreData`, which has three words.
        if unsafe { self.sos.method::<Store>(4)(self.sos.this(), store.as_mut_ptr()) } != OK {
            return None;
        }
        let count = (store[2] as u32 as usize).min(64);
        let mut list = vec![0; count];
        let mut found = 0;
        // SAFETY: `GetAppDomainList`, with room for `count`.
        let done = unsafe { self.sos.method::<List>(5)(self.sos.this(), count as u32, list.as_mut_ptr(), &mut found) };
        list.truncate(found as usize);
        (done == OK).then(|| list.into_iter().map(narrow).collect())
    }

    /// A method that takes an address and fills a list of addresses.
    fn list(&self, place: usize, of: u64) -> Vec<u64> {
        // The count of the first of these two is signed, which makes no difference here.
        type List = unsafe extern "system" fn(*mut c_void, u64, u32, *mut u64, *mut u32) -> i32;
        // SAFETY: Each place this is used with is such a method.
        let ask = unsafe { self.sos.method::<List>(place) };
        let mut count = 0;
        // SAFETY: Without room it only counts.
        if unsafe { ask(self.sos.this(), wide(of), 0, std::ptr::null_mut(), &mut count) } < 0 {
            return Vec::new();
        }
        let mut list = vec![0; (count as usize).min(MOST_LISTED)];
        let mut found = 0;
        // SAFETY: There is room for as many as it is told.
        let done = unsafe { ask(self.sos.this(), wide(of), list.len() as u32, list.as_mut_ptr(), &mut found) };
        list.truncate(if done < 0 { 0 } else { found as usize });
        list.into_iter().map(narrow).collect()
    }

    pub fn loaded(&self) -> Option<(Vec<u64>, Vec<Module>)> {
        let domains = self.domains()?;
        let mut modules: Vec<Module> = Vec::new();
        for domain in &domains {
            // `GetAssemblyList` and `GetAssemblyModuleList`.
            for assembly in self.list(9, *domain) {
                for address in self.list(15, assembly) {
                    if modules.iter().any(|m| m.address == address) {
                        continue;
                    }
                    // `GetModuleData`: [2] where the file is, [6] whether it is made up.
                    if let Some(about) = self.about::<40>(13, address) {
                        modules.push(Module { address, image: narrow(about[2]), made_up: about[6] as u32 != 0 });
                    }
                }
            }
        }
        Some((domains, modules))
    }

    pub fn classes(&self, module: u64) -> Vec<(u32, u64)> {
        type Each = unsafe extern "system" fn(u32, u64, *mut c_void);
        type Traverse = unsafe extern "system" fn(*mut c_void, u32, u64, Each, *mut c_void) -> i32;
        unsafe extern "system" fn each(line: u32, table: u64, out: *mut c_void) {
            // SAFETY: It is the list given below.
            let out = unsafe { &mut *out.cast::<Vec<(u32, u64)>>() };
            if table != 0 && out.len() < 1 << 20 {
                out.push((line, narrow(table)));
            }
        }
        let mut out: Vec<(u32, u64)> = Vec::new();
        let to: *mut Vec<(u32, u64)> = &mut out;
        // SAFETY: `TraverseModuleMap`, of types to method tables. The list outlives the call.
        unsafe { self.sos.method::<Traverse>(14)(self.sos.this(), 0, wide(module), each, to.cast()) };
        out
    }

    /// The fields that a class adds to its parent's.
    fn fields(&self, table: u64, parent: u64) -> Vec<Field> {
        let mut out = Vec::new();
        // `GetMethodTableFieldData`: [0] counts, [1] the first one.
        let Some(fields) = self.about::<8>(39, table) else { return out };
        let parents = if parent == 0 { None } else { self.about::<8>(39, parent) };
        // Instance fields count those of the parents too.
        let inherited = parents.map_or(0, |p| p[0] as u16);
        let mut left = ((fields[0] as u16).saturating_sub(inherited), (fields[0] >> 16) as u16);
        let mut at = narrow(fields[1]);
        while at != 0 && left != (0, 0) && out.len() < MOST_FIELDS {
            // `GetFieldDescData`.
            let Some(field) = self.about::<16>(42, at) else { break };
            let is_static = (field[6] >> 32) as u32 != 0;
            let count = if is_static { &mut left.1 } else { &mut left.0 };
            *count = count.saturating_sub(1);
            out.push(Field {
                line: (field[3] >> 32) as u32 & 0xff_ffff,
                element: field[0] as u32,
                offset: u64::from(field[5] as u32),
                is_static,
                per_thread: (field[5] >> 32) as u32 != 0,
            });
            at = narrow(field[7]);
        }
        out
    }

    /// On the Framework: `GetDomainLocalModuleDataFromModule`, and for what all domains share, such as `mscorlib`, the
    /// same by domain. [4] where the static fields with references are, [5] those without.
    fn module_statics(&self, module: u64) -> Option<[u64; 8]> {
        if let Some(found) = self.about::<8>(57, module) {
            return Some(found);
        }
        type ByDomain = unsafe extern "system" fn(*mut c_void, u64, i32, *mut u64) -> i32;
        // `GetModuleData`: [8] the number of the module in a domain.
        let number = self.about::<40>(13, module)?[8] as i32;
        // The first is the one that the program runs in.
        self.domains()?.into_iter().find_map(|domain| {
            let mut out = [0; 8];
            // SAFETY: `GetDomainLocalModuleDataFromAppDomain`, whose struct the 8 words hold.
            let done =
                unsafe { self.sos.method::<ByDomain>(56)(self.sos.this(), wide(domain), number, out.as_mut_ptr()) };
            (done == OK && out[5] != 0).then_some(out)
        })
    }

    /// Where the static fields of a class are: those without references, and those with.
    fn statics(&self, table: u64, module: u64) -> (u64, u64) {
        type Base = unsafe extern "system" fn(*mut c_void, u64, *mut u64, *mut u64) -> i32;
        // .NET 9 on has them by class, what is before it by module.
        let Some(sos) = &self.sos14 else {
            return self.module_statics(module).map_or((0, 0), |found| (narrow(found[5]), narrow(found[4])));
        };
        let (mut plain, mut refs) = (0, 0);
        // SAFETY: `ISOSDacInterface14::GetStaticBaseAddress`.
        let done = unsafe { sos.method::<Base>(3)(sos.this(), wide(table), &mut plain, &mut refs) };
        if done == OK { (narrow(plain), narrow(refs)) } else { (0, 0) }
    }

    pub fn class(&self, table: u64) -> Option<Class> {
        let about = self.method_table(table)?;
        let (module, parent) = (narrow(about[1]), narrow(about[3]));
        let fields = self.fields(table, parent);
        let statics = if fields.iter().any(|f| f.is_static) { self.statics(table, module) } else { (0, 0) };
        Some(Class { module, line: about[6] as u32 & 0xff_ffff, parent, fields, statics })
    }

    /// The code of a method of a module, by its number in the file, if there is some.
    pub fn code(&self, module: u64, token: u32) -> Option<(u64, u64)> {
        type From = unsafe extern "system" fn(*mut c_void, u64, u32, *mut u64) -> i32;
        type About = unsafe extern "system" fn(*mut c_void, u64, u64, *mut u64, u32, *mut c_void, *mut u32) -> i32;
        let mut method = 0;
        // SAFETY: `GetMethodDescFromToken`.
        let found = unsafe { self.sos.method::<From>(24)(self.sos.this(), wide(module), token, &mut method) };
        if found != OK || method == 0 {
            return None;
        }
        let mut out = [0u64; 40];
        let none = std::ptr::null_mut();
        // SAFETY: `GetMethodDescData`, asking for no older versions of the code.
        let ask = unsafe { self.sos.method::<About>(20) };
        // SAFETY: The 40 words hold its struct.
        let done = unsafe { ask(self.sos.this(), method, 0, out.as_mut_ptr(), 0, none, std::ptr::null_mut()) };
        let start = narrow(out[2]);
        if done != OK || out[0] as u32 == 0 || start == 0 || start == narrow(u64::MAX) {
            return None;
        }
        // `GetCodeHeaderData`: [4] the size.
        let size = self.about::<16>(26, start).map_or(1, |header| header[4] & 0xffff_ffff);
        Some((start, size.max(1)))
    }

    /// Where the runtime puts code next, in each of its heaps: this changes when it has compiled something.
    pub fn code_heaps(&self) -> Vec<(u64, u64, u64)> {
        type Managers = unsafe extern "system" fn(*mut c_void, u32, *mut [u64; 3], *mut u32) -> i32;
        type Heaps = unsafe extern "system" fn(*mut c_void, u64, u32, *mut [u64; 3], *mut u32) -> i32;
        let this = self.sos.this();
        let mut managers = [[0; 3]; 8];
        let mut count = 0;
        // SAFETY: `GetJitManagerList`. It says how many there are only when not given anywhere to put them.
        let ask = unsafe { self.sos.method::<Managers>(27) };
        // SAFETY: Without room it only counts.
        if unsafe { ask(this, 0, std::ptr::null_mut(), &mut count) } != OK {
            return Vec::new();
        }
        let count = count.min(8);
        // SAFETY: There is room for `count`.
        if unsafe { ask(this, count, managers.as_mut_ptr(), std::ptr::null_mut()) } != OK {
            return Vec::new();
        }
        let mut out = Vec::new();
        for manager in managers.iter().take(count as usize) {
            let mut heaps = vec![[0; 3]; 256];
            let mut found = 0;
            // SAFETY: `GetCodeHeapList`, with room for 256. The address is as it came.
            let ask = unsafe { self.sos.method::<Heaps>(68) };
            // SAFETY: As above.
            if unsafe { ask(this, manager[0], 256, heaps.as_mut_ptr(), &mut found) } != OK {
                continue;
            }
            for heap in heaps.iter().take(found as usize) {
                // Of the usual kind only where its bookkeeping is comes back, which has in it where the next code goes.
                let next = match heap[0] as u32 {
                    0 => self.hash_of(narrow(heap[1])),
                    _ => narrow(heap[2]),
                };
                out.push((narrow(manager[0]), narrow(heap[1]), next));
            }
        }
        out
    }

    fn hash_of(&self, at: u64) -> u64 {
        let mut bytes = [0; 256];
        let mut hasher = DefaultHasher::new();
        if self.target.read(at, &mut bytes) == bytes.len() {
            bytes.hash(&mut hasher);
        }
        hasher.finish()
    }
}
