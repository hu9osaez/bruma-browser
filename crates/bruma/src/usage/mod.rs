//! What each process uses, and how that adds up for the tabs and the rest of the browser.
//! WebKit does not say publicly which process is of whom, so this is the one place that asks with names that are not public.

pub mod window;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::mem;
use std::ptr;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol};
use objc2::{msg_send, sel};
use objc2_foundation::{NSArray, NSComparisonResult, NSString};
use objc2_web_kit::WKWebView;

use bruma_core::language::{self, Language};

pub type Pid = c_int;

const MB: f64 = 1024.0 * 1024.0;
/// Over less time than this, the share of a core says nothing.
const SHORTEST: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    at: Instant,
    /// When the process began. Another one can get its number later.
    started: u64,
    /// In bytes, as Activity Monitor counts it.
    memory: u64,
    /// Of all the cores.
    time: Duration,
}

impl Reading {
    pub fn memory_mb(&self) -> f64 {
        self.memory as f64 / MB
    }
}

/// `None` when the process ended.
pub fn read(process: Pid) -> Option<Reading> {
    /// Version 0 of what the system fills in. Its times are in ticks.
    #[repr(C)]
    #[derive(Default)]
    struct Usage {
        uuid: [u8; 16],
        user: u64,
        system: u64,
        wakeups: [u64; 2],
        page_ins: u64,
        wired: u64,
        resident: u64,
        footprint: u64,
        started: u64,
        ended: u64,
    }
    unsafe extern "C" {
        fn proc_pid_rusage(pid: Pid, version: c_int, usage: *mut Usage) -> c_int;
    }
    let mut usage = Usage::default();
    // SAFETY: `Usage` is what version 0 asks for.
    let found = process > 0 && unsafe { proc_pid_rusage(process, 0, &mut usage) } == 0;
    found.then(|| Reading {
        at: Instant::now(),
        started: usage.started,
        memory: usage.footprint,
        time: Duration::from_nanos(((usage.user + usage.system) as f64 * tick()) as u64),
    })
}

/// In nanoseconds.
fn tick() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Timebase {
        nanoseconds: u32,
        ticks: u32,
    }
    unsafe extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> c_int;
    }
    static TICK: OnceLock<f64> = OnceLock::new();
    *TICK.get_or_init(|| {
        let mut info = Timebase::default();
        // SAFETY: the system fills in the two numbers.
        unsafe { mach_timebase_info(&mut info) };
        f64::from(info.nanoseconds) / f64::from(info.ticks)
    })
}

/// The process that shows `page`. `None` before it loads anything.
pub fn process_of(page: &WKWebView) -> Option<Pid> {
    if !page.respondsToSelector(sel!(_webProcessIdentifier)) {
        return None;
    }
    // SAFETY: it takes nothing and returns a process number.
    let process: Pid = unsafe { msg_send![page, _webProcessIdentifier] };
    (process > 0).then_some(process)
}

#[derive(Default)]
pub struct Engine {
    /// Network and graphics, for all the pages.
    pub shared: Vec<Pid>,
    /// One for a page, or for several of the same site. Some have none: one waits for the next page, and others keep one
    /// that somebody just left.
    pub pages: Vec<Pid>,
}

/// `None` when WebKit does not say it.
pub fn engine() -> Option<Engine> {
    let pool = AnyClass::get(c"WKProcessPool")?;
    let (network, graphics, pages) = (
        sel!(_networkingProcessInfo),
        sel!(_gpuProcessInfo),
        sel!(_webContentProcessInfo),
    );
    let answers = |name| -> bool { unsafe { msg_send![pool, respondsToSelector: name] } };
    if ![network, graphics, pages].into_iter().all(answers) {
        return None;
    }
    // SAFETY: they take nothing. There is one process for graphics at most, and a list of the others.
    let (network, graphics, pages) = unsafe {
        let network: Option<Retained<NSArray>> = msg_send![pool, _networkingProcessInfo];
        let graphics: Option<Retained<AnyObject>> = msg_send![pool, _gpuProcessInfo];
        let pages: Option<Retained<NSArray>> = msg_send![pool, _webContentProcessInfo];
        (network, graphics, pages)
    };
    let number = |info: Retained<AnyObject>| -> Pid { unsafe { msg_send![&info, pid] } };
    let numbers = |list: Option<Retained<NSArray>>| {
        let list = list.map(|list| list.to_vec()).unwrap_or_default();
        list.into_iter().map(number)
    };
    Some(Engine {
        shared: numbers(network).chain(graphics.map(number)).collect(),
        pages: numbers(pages).collect(),
    })
}

/// Every process that macOS starts for this one, which includes what graphics and sound need and WebKit does not know.
/// `None` when macOS does not say it, or when it counts all of them for the app that started Bruma, such as a terminal.
pub fn helpers() -> Option<Vec<Pid>> {
    type Responsible = unsafe extern "C" fn(Pid) -> Pid;
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        fn proc_listallpids(buffer: *mut Pid, size: c_int) -> c_int;
    }
    /// The libraries that are already here.
    const ANYWHERE: *mut c_void = ptr::without_provenance_mut(-2_isize as usize);
    const NAME: &CStr = c"responsibility_get_pid_responsible_for_pid";
    // SAFETY: it has had this signature since it exists. Not linked, because without it Bruma would not even open.
    let responsible = unsafe {
        let found = dlsym(ANYWHERE, NAME.as_ptr());
        mem::transmute::<*mut c_void, Option<Responsible>>(found)?
    };
    let own = std::process::id() as Pid;
    let is_own = |process: &Pid| unsafe { responsible(*process) } == own;
    if !is_own(&own) {
        return None;
    }
    // Some may start between the two calls.
    let room = unsafe { proc_listallpids(ptr::null_mut(), 0) }.max(0) as usize + 64;
    let mut all: Vec<Pid> = vec![0; room];
    let size = mem::size_of_val(&*all) as c_int;
    // SAFETY: `all` has that size.
    let count = unsafe { proc_listallpids(all.as_mut_ptr(), size) };
    all.truncate(count.max(0) as usize);
    all.retain(|process| *process > 0 && *process != own && is_own(process));
    Some(all)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Use {
    /// In bytes.
    pub memory: u64,
    /// In percent of one core. `None` until there are two readings.
    pub cpu: Option<f64>,
}

impl Use {
    pub const NOTHING: Self = Self {
        memory: 0,
        cpu: Some(0.0),
    };

    /// What is not known yet does not count.
    pub fn sum(all: impl IntoIterator<Item = Self>) -> Self {
        all.into_iter().fold(Self::default(), |sum, one| Self {
            memory: sum.memory + one.memory,
            cpu: match (sum.cpu, one.cpu) {
                (Some(a), Some(b)) => Some(a + b),
                (a, b) => a.or(b),
            },
        })
    }
}

/// Finds the share of a core of each process, from one reading to the next.
#[derive(Default)]
pub struct Meter {
    /// The reading to compare the next one with, and what the last comparison gave.
    last: HashMap<Pid, (Reading, Option<f64>)>,
}

impl Meter {
    pub fn measure(&mut self, readings: HashMap<Pid, Reading>) -> HashMap<Pid, Use> {
        let compared = readings.iter().map(|(process, now)| {
            let last = self.last.get(process);
            let last = last.filter(|(last, _)| last.started == now.started);
            let kept = match last {
                None => (*now, None),
                Some((last, cpu)) if now.at - last.at < SHORTEST => (*last, *cpu),
                Some((last, _)) => {
                    let used = now.time.saturating_sub(last.time).as_secs_f64();
                    let share = 100.0 * used / (now.at - last.at).as_secs_f64();
                    (*now, Some(share))
                }
            };
            (*process, kept)
        });
        self.last = compared.collect();
        let uses = readings.into_iter().map(|(process, now)| {
            let (memory, cpu) = (now.memory, self.last[&process].1);
            (process, Use { memory, cpu })
        });
        uses.collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Share {
    Own(Use),
    /// It only has processes of the owner at this position, where they already count.
    With(usize),
}

/// Gives every process to the first of its owners.
pub fn share(owners: &[Vec<Pid>], uses: &HashMap<Pid, Use>) -> Vec<Share> {
    let mut taken = HashMap::new();
    let shares = owners.iter().enumerate().map(|(index, processes)| {
        let mut own = Vec::new();
        let mut other = None;
        for process in processes {
            match *taken.entry(*process).or_insert(index) {
                first if first == index => own.extend(uses.get(process)),
                first => other = Some(first),
            }
        }
        match other {
            Some(first) if own.is_empty() => Share::With(first),
            _ if processes.is_empty() => Share::Own(Use::NOTHING),
            _ => Share::Own(Use::sum(own.into_iter().copied())),
        }
    });
    shares.collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line<T> {
    pub who: T,
    pub name: String,
    pub detail: String,
    /// For a `Share::With`, what the other one uses, so that they are together in the list.
    pub uses: Use,
    /// Whether `uses` counts here.
    pub counts: bool,
}

/// A tab that sleeps says nothing about the others, so without any reading of them the share of a core is not known.
pub fn total<T>(lines: &[Line<T>]) -> Use {
    let runs = |line: &&Line<T>| line.counts && line.uses != Use::NOTHING;
    Use::sum(lines.iter().filter(runs).map(|line| line.uses))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Column {
    Name,
    Memory,
    Cpu,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    pub by: Column,
    pub ascending: bool,
}

/// The ones that are equal stay as they are.
pub fn sort<T>(lines: &mut [Line<T>], order: Order) {
    lines.sort_by(|a, b| {
        let ascending = match order.by {
            Column::Name => compare_names(&a.name, &b.name),
            Column::Memory => a.uses.memory.cmp(&b.uses.memory),
            Column::Cpu => {
                let cpu = |line: &Line<T>| line.uses.cpu.unwrap_or(-1.0);
                cpu(a).total_cmp(&cpu(b))
            }
        };
        if order.ascending {
            ascending
        } else {
            ascending.reverse()
        }
    });
}

/// As the Finder does.
fn compare_names(a: &str, b: &str) -> Ordering {
    match NSString::from_str(a).localizedStandardCompare(&NSString::from_str(b)) {
        NSComparisonResult::Ascending => Ordering::Less,
        NSComparisonResult::Same => Ordering::Equal,
        _ => Ordering::Greater,
    }
}

pub fn memory_text(bytes: u64) -> String {
    format!("{} MB", number(bytes as f64 / MB))
}

/// For the big figure, which can be many times that of a tab.
pub fn total_text(bytes: u64) -> String {
    let mb = bytes as f64 / MB;
    if mb < 1000.0 {
        memory_text(bytes)
    } else {
        format!("{} GB", decimals(mb / 1024.0))
    }
}

pub fn cpu_text(cpu: Option<f64>) -> String {
    cpu.map_or_else(|| "–".into(), |cpu| language::percent(number(cpu)))
}

fn number(value: f64) -> String {
    if value < 0.05 {
        "0".into()
    } else if value < 9.95 {
        decimals(value)
    } else {
        format!("{value:.0}")
    }
}

fn decimals(value: f64) -> String {
    Language::current().tenths(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uses(of: &[(Pid, u64, f64)]) -> HashMap<Pid, Use> {
        let one = |(process, memory, cpu): &(Pid, u64, f64)| {
            let cpu = Some(*cpu);
            let memory = *memory;
            (*process, Use { memory, cpu })
        };
        of.iter().map(one).collect()
    }

    fn own(memory: u64, cpu: f64) -> Share {
        let cpu = Some(cpu);
        Share::Own(Use { memory, cpu })
    }

    #[test]
    fn a_process_counts_once() {
        let uses = uses(&[(1, 10, 1.0), (2, 20, 2.0), (3, 30, 3.0)]);
        let owners = [vec![1], vec![1], vec![], vec![2, 3], vec![3, 1]];
        let shares = [
            own(10, 1.0),
            Share::With(0),
            own(0, 0.0),
            own(50, 5.0),
            Share::With(0),
        ];
        assert_eq!(share(&owners, &uses), shares);
    }

    #[test]
    fn a_process_that_just_ended_uses_nothing() {
        assert_eq!(
            share(&[vec![7]], &HashMap::new()),
            [Share::Own(Use::default())]
        );
    }

    fn line(name: &str, memory: u64, cpu: Option<f64>, counts: bool) -> Line<()> {
        Line {
            who: (),
            name: name.into(),
            detail: String::new(),
            uses: Use { memory, cpu },
            counts,
        }
    }

    #[test]
    fn the_total_leaves_out_what_counts_in_another_line() {
        let lines = [
            line("a", 5, Some(1.5), true),
            line("b", 5, Some(1.5), false),
            line("c", 2, None, true),
        ];
        let cpu = Some(1.5);
        assert_eq!(total(&lines), Use { memory: 7, cpu });
        let asleep = line("d", 0, Some(0.0), true);
        assert_eq!(total(&[lines[2].clone(), asleep]).cpu, None);
    }

    #[test]
    fn sorts_by_any_column() {
        let sorted = |by, ascending| {
            let mut lines = [
                line("Zorro", 5, None, true),
                line("árbol", 9, Some(0.0), true),
                line("Página 10", 5, Some(7.0), false),
                line("Página 9", 1, Some(80.0), true),
            ];
            sort(&mut lines, Order { by, ascending });
            lines.map(|line| line.name).join(", ")
        };
        let names = sorted(Column::Name, true);
        assert_eq!(names, "árbol, Página 9, Página 10, Zorro");
        // The ones with the same memory do not change places in either direction.
        let memory = sorted(Column::Memory, false);
        assert_eq!(memory, "árbol, Zorro, Página 10, Página 9");
        let memory = sorted(Column::Memory, true);
        assert_eq!(memory, "Página 9, Zorro, Página 10, árbol");
        let cpu = sorted(Column::Cpu, false);
        assert_eq!(cpu, "Página 9, Página 10, árbol, Zorro");
    }

    #[test]
    fn writes_figures_in_spanish() {
        let mb = |mb: f64| (mb * MB) as u64;
        assert_eq!(memory_text(0), "0 MB");
        assert_eq!(memory_text(mb(3.44)), "3,4 MB");
        assert_eq!(memory_text(mb(9.96)), "10 MB");
        assert_eq!(memory_text(mb(1234.4)), "1234 MB");
        assert_eq!(total_text(mb(999.0)), "999 MB");
        assert_eq!(total_text(mb(1536.0)), "1,5 GB");
        assert_eq!(cpu_text(None), "–");
        assert_eq!(cpu_text(Some(0.01)), "0 %");
        assert_eq!(cpu_text(Some(2.25)), "2,2 %");
        assert_eq!(cpu_text(Some(101.6)), "102 %");
    }

    #[test]
    fn the_share_of_a_core_is_the_time_between_two_readings() {
        let start = Instant::now();
        let reading = |at: u64, started, time| Reading {
            at: start + Duration::from_millis(at),
            started,
            memory: 1,
            time: Duration::from_millis(time),
        };
        let mut meter = Meter::default();
        let mut cpu = |one| meter.measure(HashMap::from([(1, one)]))[&1].cpu;
        assert_eq!(cpu(reading(0, 5, 100)), None);
        assert_eq!(cpu(reading(2000, 5, 1100)), Some(50.0));
        // Too soon to say anything else, and the next one compares with the one before.
        assert_eq!(cpu(reading(2500, 5, 1600)), Some(50.0));
        assert_eq!(cpu(reading(4000, 5, 3100)), Some(100.0));
        // Another process with the same number.
        assert_eq!(cpu(reading(6000, 6, 10)), None);
    }

    #[test]
    fn reads_this_process() {
        unsafe extern "C" {
            fn clock() -> u64;
        }
        // SAFETY: it takes nothing. What the whole process spent, other tests too, in microseconds.
        let spent = || Duration::from_micros(unsafe { clock() });
        let process = std::process::id() as Pid;
        let before = spent();
        let first = read(process).unwrap();
        let start = spent();
        while spent().saturating_sub(start) < Duration::from_millis(50) {}
        let end = spent();
        let second = read(process).unwrap();
        let after = spent();
        assert!(first.memory_mb() > 0.5);
        // The two clocks do not round alike.
        let (time, margin) = (second.time - first.time, Duration::from_millis(5));
        assert!(time + margin >= end - start, "{time:?}");
        assert!(time <= after - before + margin, "{time:?}");
        assert_eq!(first.started, second.started);
        assert_eq!(read(0), None);
    }
}
