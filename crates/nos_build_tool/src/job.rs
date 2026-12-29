//! A build running in the background (Unreal: Live Coding's compile, or the
//! editor running UnrealBuildTool): its steps run one after the other, each a
//! program (CMake), what they say comes line by line as it's said, and it can
//! be cancelled, which stops the programs it started and only those (on
//! Windows a job object holds them: the compiler and linker CMake starts go
//! with it).
//!
//! ```ignore
//! let mut job = BuildJob::start(build.steps(&cmake));
//! // each frame:
//! for event in job.poll() { /* BuildEvent::Line, Step, Finished */ }
//! ```

use std::{
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// How long the output of a step that ended is still read: a program it
/// started that's still running (Visual C++'s PDB server) may keep it open.
const DRAIN: Duration = Duration::from_secs(2);

/// One program a build runs, and what it's called in what's said about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuildStep {
    /// What it does, said as it starts and if it fails: "set up the game's C++",
    /// "build the game's program".
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The folder it runs in; none: this program's own.
    pub dir: Option<PathBuf>,
    /// Environment variables it runs without (one that would send its output
    /// elsewhere).
    pub env_removed: Vec<String>,
    /// Environment variables it runs with, and their values (`NO_COLOR`: what it
    /// says without colour codes).
    pub env_added: Vec<(String, String)>,
}

impl BuildStep {
    /// The program as this step runs it: its arguments, folder and environment,
    /// its input closed and its output read.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        // On Windows without a console window (the compiler never opens one).
        command.args(&self.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(dir) = &self.dir {
            command.current_dir(dir);
        }
        for name in &self.env_removed {
            command.env_remove(name);
        }
        for (name, value) in &self.env_added {
            command.env(name, value);
        }
        // MSBuild's workers end with the build (its job is closed then), so none
        // is left for another build, Visual Studio's, to take up and lose.
        command.env("MSBUILDDISABLENODEREUSE", "1");
        command
    }
}

/// What a running build says.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildEvent {
    /// A step starts (its name).
    Step(String),
    /// A line of what its program said (its output and its errors, as each comes).
    Line(String),
    /// It's over: the last event.
    Finished(BuildEnd),
}

/// How a build ended.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildEnd {
    Succeeded,
    /// A step failed: why, in words.
    Failed(String),
    /// [`BuildJob::cancel`] stopped it.
    Cancelled,
}

/// A build running in a thread of its own. Dropping it cancels it. It can be
/// kept anywhere (it's `Send` and `Sync`: an app's resource).
pub struct BuildJob {
    /// In a mutex only so the job can be shared; it's only taken by `&mut self`.
    events: Mutex<Receiver<BuildEvent>>,
    group: Arc<Group>,
    finished: bool,
}

impl BuildJob {
    /// Starts `steps` in the background, one after the other until one fails.
    pub fn start(steps: Vec<BuildStep>) -> Self {
        let (sender, events) = mpsc::channel();
        let group = Arc::new(Group::new());
        let running = group.clone();
        thread::Builder::new()
            .name("nos build".into())
            .spawn(move || {
                let end = run_steps(&steps, &running, &sender);
                let _ = sender.send(BuildEvent::Finished(end));
            })
            .expect("a thread can be started");
        Self { events: Mutex::new(events), group, finished: false }
    }

    /// What it has said since the last poll, without waiting.
    pub fn poll(&mut self) -> Vec<BuildEvent> {
        let said: Vec<BuildEvent> = self.receiver().try_iter().collect();
        self.note_end(&said);
        said
    }

    /// What it says until it ends, or until `timeout` has passed.
    pub fn wait(&mut self, timeout: Duration) -> Vec<BuildEvent> {
        let until = Instant::now() + timeout;
        let mut said = Vec::new();
        while !self.finished {
            let left = until.saturating_duration_since(Instant::now());
            let got = self.receiver().recv_timeout(left);
            match got {
                Ok(event) => {
                    self.note_end(std::slice::from_ref(&event));
                    said.push(event);
                }
                Err(_) => break,
            }
        }
        said
    }

    fn receiver(&mut self) -> &Receiver<BuildEvent> {
        self.events.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn note_end(&mut self, said: &[BuildEvent]) {
        if said.iter().any(|e| matches!(e, BuildEvent::Finished(_))) {
            self.finished = true;
        }
    }

    /// Whether its last event ([`BuildEvent::Finished`]) has been given.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Stops it: the program running now and every program it started, no
    /// others; no further step starts. It ends with [`BuildEnd::Cancelled`].
    pub fn cancel(&self) {
        self.group.stop();
    }
}

impl Drop for BuildJob {
    fn drop(&mut self) {
        if !self.finished {
            self.group.stop();
        }
    }
}

fn run_steps(steps: &[BuildStep], group: &Group, sender: &Sender<BuildEvent>) -> BuildEnd {
    for step in steps {
        let _ = sender.send(BuildEvent::Step(step.name.clone()));
        let mut command = step.command();
        let started = group.spawn(&mut command);
        if let Some(note) = group.take_note() {
            let _ = sender.send(BuildEvent::Line(format!("warning: {note}")));
        }
        let mut child = match started {
            Ok(Some(child)) => child,
            Ok(None) => return BuildEnd::Cancelled,
            Err(e) => return BuildEnd::Failed(format!("couldn't run {} ({}): {e}", program_name(step), step.program.display())),
        };
        let (done, drained) = mpsc::channel();
        let readers = [child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>), child.stderr.take().map(|e| Box::new(e) as _)];
        let mut reading = 0;
        for reader in readers.into_iter().flatten() {
            reading += 1;
            let (lines, done) = (sender.clone(), done.clone());
            thread::spawn(move || {
                read_lines(reader, &lines);
                let _ = done.send(());
            });
        }
        let status = child.wait();
        group.ended(&child);
        let until = Instant::now() + DRAIN;
        for _ in 0..reading {
            match drained.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        if group.stopped() {
            return BuildEnd::Cancelled;
        }
        match status {
            Ok(status) if status.success() => {}
            Ok(status) => {
                let code = status.code().map_or_else(|| "it was stopped".to_string(), |c| format!("exit code {c}"));
                return BuildEnd::Failed(format!("{} couldn't {} ({code})", program_name(step), step.name));
            }
            Err(e) => return BuildEnd::Failed(format!("{} couldn't {}: {e}", program_name(step), step.name)),
        }
    }
    BuildEnd::Succeeded
}

/// "CMake" for cmake.exe: a program's name as it's said.
fn program_name(step: &BuildStep) -> String {
    let stem = step.program.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if stem.eq_ignore_ascii_case("cmake") { "CMake".to_string() } else { stem }
}

/// Sends each line `reader` gives (any bytes: a compiler may not write UTF-8).
fn read_lines(reader: Box<dyn Read + Send>, lines: &Sender<BuildEvent>) {
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let text = String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string();
                if lines.send(BuildEvent::Line(text)).is_err() {
                    return;
                }
            }
        }
    }
}

/// The programs a build started, to be stopped together: a Windows job object
/// (each program CMake starts is in it too: MSBuild and the worker nodes it
/// leaves running, cl, link and Visual C++'s PDB server, mspdbsrv, so Cancel
/// ends those this build started as well); elsewhere the program running now.
/// The job is closed with the build, and Windows then ends what's left in it
/// (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`): an editor that crashed or was
/// ended leaves no compiler running either.
struct Group {
    state: Mutex<GroupState>,
}

struct GroupState {
    stopped: bool,
    /// The job object's handle (Windows), 0 if none could be made.
    #[cfg(windows)]
    job: usize,
    /// The program running now, if it couldn't join the job (its handle,
    /// open while it's here: [`Group::ended`] takes it away first): Cancel
    /// ends that one, not what it started.
    #[cfg(windows)]
    outside: Option<usize>,
    /// Said once in the build's output: Cancel can't stop everything.
    note: Option<String>,
    /// The program running now (elsewhere).
    #[cfg(not(windows))]
    running: Option<u32>,
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    pub type Handle = *mut c_void;

    /// `JOBOBJECT_BASIC_LIMIT_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    pub struct BasicLimits {
        pub per_process_user_time_limit: i64,
        pub per_job_user_time_limit: i64,
        pub limit_flags: u32,
        pub minimum_working_set_size: usize,
        pub maximum_working_set_size: usize,
        pub active_process_limit: u32,
        pub affinity: usize,
        pub priority_class: u32,
        pub scheduling_class: u32,
    }

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    pub struct ExtendedLimits {
        pub basic: BasicLimits,
        /// `IO_COUNTERS`.
        pub io: [u64; 6],
        pub process_memory_limit: usize,
        pub job_memory_limit: usize,
        pub peak_process_memory_used: usize,
        pub peak_job_memory_used: usize,
    }

    pub const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    pub const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    pub const CREATE_SUSPENDED: u32 = 0x4;
    pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
        pub fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, length: u32) -> i32;
        pub fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        pub fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        pub fn TerminateProcess(process: Handle, exit_code: u32) -> i32;
        pub fn CloseHandle(handle: Handle) -> i32;
        pub fn ResumeThread(thread: Handle) -> u32;
        pub fn GetLastError() -> u32;
    }

    /// A new job object whose programs Windows ends when it's closed; 0 and
    /// why if it couldn't be made.
    pub fn new_job() -> Result<usize, String> {
        // SAFETY: no attributes, no name: a new job object of this process's.
        let job = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        if job.is_null() {
            // SAFETY: no arguments.
            return Err(format!("Windows couldn't make a job object (error {})", unsafe { GetLastError() }));
        }
        let mut limits = ExtendedLimits::default();
        limits.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the job just made; `limits` is the struct this class takes, with its size.
        let set = unsafe {
            SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                (&limits as *const ExtendedLimits).cast(),
                std::mem::size_of::<ExtendedLimits>() as u32,
            )
        };
        if set == 0 {
            // SAFETY: no arguments; then the handle closed once.
            let error = unsafe { GetLastError() };
            unsafe { CloseHandle(job) };
            return Err(format!("Windows couldn't set up the job object (error {error})"));
        }
        Ok(job as usize)
    }

    /// Lets `child`, started suspended, run. False if it couldn't.
    pub fn resume(child: &std::process::Child) -> bool {
        use std::os::windows::{io::AsRawHandle, process::ChildExt};
        // SAFETY: the main thread's handle, open as long as `child` is.
        unsafe { ResumeThread(child.main_thread_handle().as_raw_handle()) != u32::MAX }
    }
}

impl Group {
    fn new() -> Self {
        #[cfg(windows)]
        let (job, note) = match win::new_job() {
            Ok(job) => (job, None),
            Err(why) => (0, Some(format!("{why}: Cancel stops only the program running, not those it started"))),
        };
        #[cfg(not(windows))]
        let note = None;
        Self {
            state: Mutex::new(GroupState {
                stopped: false,
                #[cfg(windows)]
                job,
                #[cfg(windows)]
                outside: None,
                note,
                #[cfg(not(windows))]
                running: None,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, GroupState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Starts `command` in the group, unless it was stopped (`None`). Held
    /// locked, so a stop can't come between the start and joining the group.
    /// On Windows it starts suspended, joins the job, then runs, so nothing
    /// it starts can be outside the job.
    fn spawn(&self, command: &mut Command) -> std::io::Result<Option<std::process::Child>> {
        let mut state = self.lock();
        if state.stopped {
            return Ok(None);
        }
        #[cfg(windows)]
        {
            use std::os::windows::{io::AsRawHandle, process::CommandExt};
            command.creation_flags(win::CREATE_NO_WINDOW | if state.job != 0 { win::CREATE_SUSPENDED } else { 0 });
            let mut child = command.spawn()?;
            if state.job == 0 {
                state.outside = Some(child.as_raw_handle() as usize);
                return Ok(Some(child));
            }
            // SAFETY: the job's handle, and the child's, both open.
            let joined = unsafe { win::AssignProcessToJobObject(state.job as *mut _, child.as_raw_handle()) } != 0;
            if !joined {
                // SAFETY: no arguments.
                let error = unsafe { win::GetLastError() };
                state.note.get_or_insert(format!(
                    "{} couldn't join the build's job object (Windows error {error}): Cancel stops only it, not what it starts",
                    command.get_program().to_string_lossy()
                ));
                state.outside = Some(child.as_raw_handle() as usize);
            }
            if !win::resume(&child) {
                let _ = child.kill();
                let _ = child.wait();
                state.outside = None;
                return Err(std::io::Error::other("it was started but Windows couldn't let it run"));
            }
            Ok(Some(child))
        }
        #[cfg(not(windows))]
        {
            let child = command.spawn()?;
            state.running = Some(child.id());
            Ok(Some(child))
        }
    }

    /// What's to be said about the group, once.
    fn take_note(&self) -> Option<String> {
        self.lock().note.take()
    }

    /// `child`, which `spawn` gave, has ended (before it's dropped).
    fn ended(&self, _child: &std::process::Child) {
        let mut state = self.lock();
        #[cfg(windows)]
        {
            state.outside = None;
        }
        #[cfg(not(windows))]
        {
            state.running = None;
        }
    }

    fn stopped(&self) -> bool {
        self.lock().stopped
    }

    fn stop(&self) {
        let mut state = self.lock();
        state.stopped = true;
        #[cfg(windows)]
        {
            if state.job != 0 {
                // SAFETY: the job's handle, open until the group is dropped.
                unsafe { win::TerminateJobObject(state.job as *mut _, 1) };
            }
            if let Some(process) = state.outside {
                // SAFETY: the child's handle, open while it's kept here.
                unsafe { win::TerminateProcess(process as *mut _, 1) };
            }
        }
        #[cfg(not(windows))]
        if let Some(pid) = state.running {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let job = self.lock().job;
            if job != 0 {
                // SAFETY: closed once. Windows ends what's still in it
                // (KILL_ON_JOB_CLOSE): only a build that ended or was
                // cancelled is dropped, so that's nothing, or what it left.
                unsafe { win::CloseHandle(job as *mut _) };
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// A fake build tool: Windows' own command prompt running `script`.
    fn step(name: &str, script: &str) -> BuildStep {
        let cmd = PathBuf::from(std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into()));
        BuildStep { name: name.into(), program: cmd, args: vec!["/d".into(), "/c".into(), script.into()], ..Default::default() }
    }

    fn lines(said: &[BuildEvent]) -> Vec<&str> {
        said.iter().filter_map(|e| if let BuildEvent::Line(l) = e { Some(l.as_str()) } else { None }).collect()
    }

    fn end(said: &[BuildEvent]) -> Option<&BuildEnd> {
        said.iter().find_map(|e| if let BuildEvent::Finished(end) = e { Some(end) } else { None })
    }

    #[test]
    fn steps_run_in_order_and_say_each_line() {
        let mut job = BuildJob::start(vec![step("set up", "echo configured"), step("build", "echo one& echo two 1>&2")]);
        let said = job.wait(Duration::from_secs(30));
        assert!(job.is_finished());
        assert_eq!(said.first(), Some(&BuildEvent::Step("set up".into())));
        let mut said_lines = lines(&said);
        said_lines.sort();
        assert_eq!(said_lines, ["configured", "one", "two "], "the output and the errors, each line");
        assert_eq!(end(&said), Some(&BuildEnd::Succeeded));
        assert!(said.iter().position(|e| *e == BuildEvent::Step("build".into())) > said.iter().position(|e| *e == BuildEvent::Line("configured".into())));
    }

    /// A step runs in its folder, without the variables it leaves out and with
    /// those it adds.
    #[test]
    fn a_step_runs_in_its_folder_without_what_it_leaves_out() {
        let dir = std::env::temp_dir().join(format!("nos_build_step_dir_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("NOS_STEP_TEST_LEFT_OUT", "there");
        let mut step = step("build", "cd& echo [%NOS_STEP_TEST_LEFT_OUT%]& echo [%NOS_STEP_TEST_ADDED%]");
        step.dir = Some(dir.clone());
        step.env_removed = vec!["NOS_STEP_TEST_LEFT_OUT".into()];
        step.env_added = vec![("NOS_STEP_TEST_ADDED".into(), "added".into())];
        let said = BuildJob::start(vec![step]).wait(Duration::from_secs(30));
        let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap();
        assert_eq!(canon(std::path::Path::new(lines(&said)[0])), canon(&dir), "{said:?}");
        assert_eq!(lines(&said)[1], "[%NOS_STEP_TEST_LEFT_OUT%]", "left out: cmd doesn't expand it");
        assert_eq!(lines(&said)[2], "[added]");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// MSBuild leaves no worker for another build to take up: the build's
    /// job ends them.
    #[test]
    fn msbuild_keeps_no_workers_for_later() {
        let said = BuildJob::start(vec![step("build", "echo reuse %MSBUILDDISABLENODEREUSE%")]).wait(Duration::from_secs(30));
        assert_eq!(lines(&said), ["reuse 1"]);
    }

    #[test]
    fn a_failing_step_ends_it_with_why_and_the_next_doesnt_run() {
        let mut job = BuildJob::start(vec![step("build the game's C++", "echo Door.cpp(7,5): error C2065: oops& exit 2"), step("never", "echo never")]);
        let said = job.wait(Duration::from_secs(30));
        assert_eq!(lines(&said), ["Door.cpp(7,5): error C2065: oops"]);
        assert_eq!(end(&said), Some(&BuildEnd::Failed("cmd couldn't build the game's C++ (exit code 2)".into())));
        assert!(!said.contains(&BuildEvent::Step("never".into())));
    }

    #[test]
    fn a_program_that_isnt_there_says_so() {
        let missing = BuildStep { name: "build".into(), program: PathBuf::from(r"C:\nowhere\cmake.exe"), ..Default::default() };
        let said = BuildJob::start(vec![missing]).wait(Duration::from_secs(30));
        let Some(BuildEnd::Failed(why)) = end(&said) else { panic!("{said:?}") };
        assert!(why.starts_with(r"couldn't run CMake (C:\nowhere\cmake.exe)"), "{why}");
    }

    /// Cancelled while a program it started runs (`ping`, started by the
    /// command prompt, holding the output open): both stop at once.
    #[test]
    fn cancel_stops_the_programs_it_started() {
        let mut job = BuildJob::start(vec![step("build", "echo started& ping -n 60 127.0.0.1 >nul& echo not stopped"), step("next", "echo next")]);
        let mut first = Vec::new();
        let start = Instant::now();
        while !lines(&first).contains(&"started") {
            assert!(start.elapsed() < Duration::from_secs(10), "{first:?}");
            first.extend(job.wait(Duration::from_millis(100)));
        }
        let asked = Instant::now();
        job.cancel();
        let said = job.wait(Duration::from_secs(20));
        assert_eq!(end(&said), Some(&BuildEnd::Cancelled), "{said:?}");
        assert!(asked.elapsed() < Duration::from_secs(10), "stopped, not waited for: {:?}", asked.elapsed());
        assert!(!lines(&said).contains(&"not stopped") && !said.contains(&BuildEvent::Step("next".into())));
    }

    /// The job closed without a cancel (the editor crashed or was ended):
    /// Windows ends what's in it, a program started inside one too.
    #[test]
    fn what_a_build_started_ends_with_its_job() {
        let group = Group::new();
        assert_eq!(group.take_note(), None, "the job object was made and set up");
        let cmd = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
        let mut command = Command::new(cmd);
        command.args(["/d", "/c", "ping -n 60 127.0.0.1 >nul"]).stdout(Stdio::null());
        let mut child = group.spawn(&mut command).unwrap().expect("started");
        assert_eq!(group.take_note(), None, "it joined the job");
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none(), "it runs (started suspended, then let go)");
        drop(group);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(10), "ended with the job");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
