//! One unused default agent for a local client's next ordinary open.
//! Only registration gives it a session id or publishes anything to clients.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use pi_rpc::file_cache::Stamp;
use pi_rpc::{Incoming, LaunchSpec, PiProcess};
use serde_json::json;

use super::{STOP_GRACE, Server, Work, retry_failed_login_path};

const LIFETIME: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(super) struct Standby {
    wanted: Option<PathBuf>,
    worker: Option<thread::JoinHandle<()>>,
    agent: Option<Prepared>,
}

pub(super) struct Prepared {
    spec: LaunchSpec,
    inputs: Vec<(PathBuf, Option<Stamp>)>,
    initial_settings: Option<[u8; 32]>,
    started: Instant,
    probe: Option<mpsc::Receiver<anyhow::Result<pi_rpc::Response>>>,
    pub(super) process: Arc<PiProcess>,
    pub(super) incoming: async_channel::Receiver<Incoming>,
    pub(super) work: Work,
}

// A login, install or settings change can leave the same command line.
// Keep only paths and metadata, never the contents of credentials.
fn inputs(spec: &LaunchSpec) -> Vec<(PathBuf, Option<Stamp>)> {
    let homes = pi_rpc::resolve_homes();
    let mut files = vec![
        spec.program.clone(),
        spec.launcher.clone(),
        pi_rpc::launcher_config_path(),
        homes.agent.join("auth.json"),
        homes.agent.join("models.json"),
        homes.agent.join("settings.json"),
        homes.agent.join("trust.json"),
        homes.config.join("profiles.json"),
        homes.config.join("models.json"),
        homes.config.join("permission-mode.json"),
        spec.cwd.join(".pi/settings.json"),
        spec.cwd.join(".pi/gentle-ai/profile.json"),
        spec.cwd.join(".git/gentle-ai/profile-pin.json"),
    ];
    if let Some(package) = pi_rpc::gentle_pi_root(spec) {
        files.push(package.join("package.json"));
    }
    files
        .into_iter()
        .map(|path| {
            let stamp = Stamp::of(&path);
            (path, stamp)
        })
        .collect()
}

// A fresh bundled launch adds its own npm shim before Pi reads settings.
// Compare all other keys for this one migration. Never ignore a changed or
// removed command, or keep the settings contents in the standby.
fn bootstrap_settings(path: &Path, after: bool) -> Option<[u8; 32]> {
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    let mut value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let command = value.as_object_mut()?.remove("npmCommand");
    if after {
        let command = command?;
        let [node, shim, user, global, cache, notifier] = command.as_array()?.as_slice() else {
            return None;
        };
        if !Path::new(node.as_str()?).ends_with("bin/node")
            || !Path::new(shim.as_str()?).ends_with("gentle-shell/npm")
            || !user.as_str()?.starts_with("--userconfig=")
            || !global.as_str()?.starts_with("--globalconfig=")
            || !cache.as_str()?.starts_with("--cache=")
            || notifier != "--update-notifier=false"
        {
            return None;
        }
    } else if command.is_some() {
        return None;
    }
    ring::digest::digest(&ring::digest::SHA256, value.to_string().as_bytes())
        .as_ref()
        .try_into()
        .ok()
}

impl Prepared {
    fn matches(&self, spec: &LaunchSpec) -> bool {
        if spec.program != self.spec.program
            || spec.args != self.spec.args
            || spec.env != self.spec.env
        {
            return false;
        }
        let current = inputs(spec);
        current.len() == self.inputs.len()
            && current.iter().zip(&self.inputs).all(|(now, old)| {
                now == old
                    || (now.0 == old.0
                        && now.0 == pi_rpc::resolve_homes().agent.join("settings.json")
                        && self.initial_settings.is_some()
                        && self.initial_settings == bootstrap_settings(&now.0, true))
            })
    }

    fn usable(&mut self) -> bool {
        // A noisy extension should not grow the unread startup queues
        // for the whole lifetime of the standby.
        if self.started.elapsed() >= LIFETIME
            || self.process.ended()
            || self.process.exited()
            || self.incoming.len() > 4096
            || self.process.traffic().1 > 8 * 1024 * 1024
        {
            return false;
        }
        // A client can claim a starting process immediately. No wait for
        // readiness on the open path, and no reader competing with follow.
        if let Some(probe) = &self.probe {
            match probe.try_recv() {
                Ok(Ok(response)) => {
                    self.probe = None;
                    return response.data["isStreaming"] != true
                        && response.data["isCompacting"] != true;
                }
                Err(mpsc::TryRecvError::Empty) => return true,
                _ => return false,
            }
        }
        true
    }

    fn retire(self) {
        self.process.shutdown(STOP_GRACE);
        let until = Instant::now() + STOP_GRACE * 2;
        while !self.process.exited() && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Server {
    pub(super) fn prepare_agent(self: &Arc<Self>, cwd: PathBuf) {
        let mut slot = self.standby.lock().unwrap();
        if self.stopping() {
            return;
        }
        slot.wanted = Some(cwd);
        if let Some(worker) = &slot.worker {
            worker.thread().unpark();
        } else {
            let server = self.clone();
            slot.worker = thread::Builder::new()
                .name("standby-agent".into())
                .spawn(move || server.run_standby())
                .ok();
        }
    }

    pub(super) fn stop_standby(&self) {
        let worker = {
            let mut slot = self.standby.lock().unwrap();
            slot.wanted = None;
            slot.worker.take()
        };
        if let Some(worker) = worker {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }

    pub(super) fn take_prepared(&self, cwd: &Path) -> Option<Prepared> {
        {
            let slot = self.standby.lock().unwrap();
            if slot.wanted.as_deref() != Some(cwd) || slot.agent.as_ref()?.spec.cwd != cwd {
                return None;
            }
        }
        let spec = self.agent_spec(cwd, None, None).ok()?;
        let mut slot = self.standby.lock().unwrap();
        if slot.wanted.as_deref() != Some(cwd) || slot.agent.as_ref()?.spec.cwd != cwd {
            return None;
        }
        let agent = slot.agent.as_mut()?;
        let use_agent = agent.matches(&spec) && agent.usable();
        if !use_agent {
            // Retire stale state without starting a second cold process alongside the real open.
            slot.wanted = None;
        }
        slot.worker.as_ref()?.thread().unpark();
        if use_agent { slot.agent.take() } else { None }
    }

    fn run_standby(&self) {
        loop {
            let mut slot = self.standby.lock().unwrap();
            let Some(cwd) = slot.wanted.clone() else {
                slot.worker = None;
                let agent = slot.agent.take();
                drop(slot);
                if let Some(agent) = agent {
                    agent.retire();
                }
                return;
            };
            if let Some(agent) = &mut slot.agent {
                if agent.spec.cwd == cwd {
                    if agent.usable() {
                        drop(slot);
                        thread::park_timeout(Duration::from_secs(1));
                        continue;
                    }
                    // Expiry or failure needs another explicit hint.
                    slot.wanted = None;
                }
                let old = slot.agent.take().unwrap();
                drop(slot);
                old.retire();
                continue;
            }
            drop(slot);
            let agent = self.spawn_standby(&cwd);
            let mut slot = self.standby.lock().unwrap();
            if agent.is_none() && slot.wanted.as_ref() == Some(&cwd) {
                slot.wanted = None;
                slot.worker = None;
                return;
            }
            slot.agent = agent;
        }
    }

    fn spawn_standby(&self, cwd: &Path) -> Option<Prepared> {
        // Extra arguments can select another home or resume a conversation.
        if std::env::var("GENTLE_SHELL_ARGS").is_ok_and(|args| !args.trim().is_empty())
            || self.beginning(cwd).0.is_some()
        {
            return None;
        }
        retry_failed_login_path();
        let spec = self.agent_spec(cwd, None, None).ok()?;
        let inputs = inputs(&spec);
        let initial_settings =
            bootstrap_settings(&pi_rpc::resolve_homes().agent.join("settings.json"), false);
        let started = Instant::now();
        let (process, incoming) = PiProcess::spawn(&spec).ok()?;
        let work = Work::track(&process);
        let probe = Some(process.ask(json!({"type": "get_state"})).ok()?);
        Some(Prepared {
            spec,
            inputs,
            initial_settings,
            started,
            probe,
            process,
            incoming,
            work,
        })
    }
}
