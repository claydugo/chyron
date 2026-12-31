use crate::config::{self, Config, SegmentConfig};
use serde_json::Value;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

pub type Outputs<'a> = BTreeMap<&'a str, Result<String, String>>;

const CACHE_LIFETIME_SECONDS: u64 = 7 * 86_400;

pub fn outputs<'a>(config: &'a Config, working_directory: &str, payload: &Value) -> Outputs<'a> {
    let commands: BTreeMap<&str, &SegmentConfig> = config
        .lines
        .iter()
        .flatten()
        .filter_map(|name| {
            let segment = config.segments.get(name)?;
            (segment.kind.as_deref().unwrap_or(name) == "command")
                .then_some((name.as_str(), segment))
        })
        .collect();
    std::thread::scope(|scope| {
        let mut running = Vec::new();
        for (name, segment) in commands {
            running.push((
                name,
                scope.spawn(move || run(name, segment, working_directory, payload)),
            ));
        }
        running
            .into_iter()
            .map(|(name, thread)| {
                let output = thread.join().unwrap_or_else(|_| {
                    Err(format!("segment '{name}': the command thread failed"))
                });
                (name, output)
            })
            .collect()
    })
}

fn age_seconds(path: &Path) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.elapsed().ok()?.as_secs())
}

fn run(
    name: &str,
    segment: &SegmentConfig,
    working_directory: &str,
    payload: &Value,
) -> Result<String, String> {
    let command = segment
        .command
        .as_deref()
        .ok_or_else(|| format!("segment '{name}' has type 'command' but no command"))?;
    let cache_seconds = segment.cache_seconds.unwrap_or(0);
    let mut hasher = DefaultHasher::new();
    command.hash(&mut hasher);
    working_directory.hash(&mut hasher);
    let cache_path =
        config::cache_directory().join(format!("command-{name}-{:016x}.txt", hasher.finish()));
    let cached = || std::fs::read_to_string(&cache_path).unwrap_or_default();
    if cache_seconds > 0 && age_seconds(&cache_path).is_some_and(|age| age < cache_seconds) {
        return Ok(cached());
    }
    let timeout = Duration::from_millis(segment.timeout_milliseconds.unwrap_or(500));
    let output =
        execute(command, working_directory, payload.to_string(), timeout).unwrap_or_else(cached);
    if cache_seconds > 0 {
        store(&cache_path, &output, cache_seconds);
    }
    Ok(output)
}

fn store(path: &Path, output: &str, cache_seconds: u64) {
    let directory = config::cache_directory();
    let _ = std::fs::create_dir_all(&directory);
    let partial = path.with_extension(format!("{}.partial", std::process::id()));
    if std::fs::write(&partial, output).is_ok() {
        let _ = std::fs::rename(&partial, path);
    }
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with("command-")
            && age_seconds(&entry.path())
                .is_some_and(|age| age > CACHE_LIFETIME_SECONDS.max(cache_seconds))
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

pub fn shell() -> Option<PathBuf> {
    if !cfg!(windows) {
        return Some(PathBuf::from("sh"));
    }
    if let Some(bash) = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_file())
    {
        let sibling = bash.with_file_name("sh.exe");
        return Some(if sibling.is_file() { sibling } else { bash });
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|directory| {
        let direct = directory.join("sh.exe");
        if direct.is_file() {
            return Some(direct);
        }
        if !directory.join("git.exe").is_file() {
            return None;
        }
        [
            directory.with_file_name("bin").join("sh.exe"),
            directory.with_file_name("usr").join("bin").join("sh.exe"),
            directory
                .with_file_name("apps")
                .join("git")
                .join("current")
                .join("bin")
                .join("sh.exe"),
        ]
        .into_iter()
        .find(|candidate| candidate.is_file())
    })
}

fn execute(
    command: &str,
    working_directory: &str,
    input: String,
    timeout: Duration,
) -> Option<String> {
    let mut process = Command::new(shell()?);
    process
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if Path::new(working_directory).is_dir() {
        process.current_dir(working_directory);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut process, 0);
    let deadline = Instant::now() + timeout;
    let mut child = process.spawn().ok()?;
    #[cfg(windows)]
    let job = crate::windows::Job::containing(&child);
    let mut stdin = child.stdin.take()?;
    let mut stdout = child.stdout.take()?;
    std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(count @ 1..) = stdout.read(&mut buffer) {
            if sender.send(buffer[..count].to_vec()).is_err() {
                return;
            }
        }
    });
    if let Some(output) = collect(&mut child, &receiver, deadline) {
        return Some(String::from_utf8_lossy(&output).trim_end().to_owned());
    }
    #[cfg(windows)]
    if let Some(job) = &job {
        job.terminate();
    }
    #[cfg(unix)]
    let _ = Command::new("pkill")
        .args(["-KILL", "-g", &child.id().to_string()])
        .status();
    let _ = child.kill();
    let _ = child.wait();
    None
}

fn collect(child: &mut Child, receiver: &Receiver<Vec<u8>>, deadline: Instant) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    let pause = Duration::from_millis(5);
    let mut drain_until: Option<Instant> = None;
    loop {
        let limit = drain_until.map_or(deadline, |settle| settle.min(deadline));
        let Some(remaining) = limit.checked_duration_since(Instant::now()) else {
            while let Ok(chunk) = receiver.try_recv() {
                output.extend(chunk);
            }
            return drain_until.map(|_| output);
        };
        match receiver.recv_timeout(remaining.min(pause)) {
            Ok(chunk) => output.extend(chunk),
            Err(RecvTimeoutError::Disconnected) => {
                if drain_until.is_some() || matches!(child.try_wait(), Ok(Some(_))) {
                    return Some(output);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(RecvTimeoutError::Timeout) => {
                if drain_until.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
                    drain_until = Some(Instant::now() + Duration::from_millis(50));
                }
            }
        }
    }
}
