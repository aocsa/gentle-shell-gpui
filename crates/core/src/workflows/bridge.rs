//! The bridge to another machine's workflow service over the system ssh
//! (`gentle-workflows bridge`): what ssh is given, and the newline-delimited
//! JSON both ways. The app's platform layer runs the processes.
use crate::remote_machines::SshAddress;
use serde_json::{Value, json};

/// Where a workflow service runs. Fixed for as long as a value lives.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// This machine's private socket.
    Local,
    Ssh(SshTarget),
    /// A machine with no SSH address: only its server reaches it. The key the
    /// machine list knows it by.
    Server(String),
}

/// An ssh login, made only by [`Target::ssh`], so always a checked one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SshTarget {
    destination: String,
    port: Option<u16>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BadDestination;

/// Why a registered machine has no [`Target`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoTarget {
    /// No SSH address: paired or on the tailnet, which [`Target::server`]
    /// reaches, or no machine at all.
    NotSsh,
    /// Its SSH address is one [`Target::ssh`] refuses.
    Refused,
    /// It is no longer in the list of machines.
    Removed,
}

impl SshTarget {
    /// `[user@]host`, or a `Host` of the person's ssh config.
    pub fn destination(&self) -> &str {
        &self.destination
    }

    /// `None`: ssh's own choice.
    pub fn port(&self) -> Option<u16> {
        self.port
    }
}

impl Target {
    /// The key the machine list knows the machine by; `None` for this
    /// computer.
    pub fn machine_key(&self) -> Option<String> {
        match self {
            Self::Local => None,
            Self::Ssh(login) => {
                let address = SshAddress {
                    destination: login.destination.clone(),
                    port: login.port,
                };
                Some(address.to_url())
            }
            Self::Server(key) => Some(key.clone()),
        }
    }

    /// A machine with no SSH address, which only its server reaches: paired
    /// or on the tailnet. Never this computer.
    pub fn server(key: &str) -> Option<Self> {
        let server = key.starts_with("SHA256:") || key.starts_with("tailscale://");
        server.then(|| Self::Server(key.into()))
    }

    /// The service of the machine whose key in the machine list is `key`,
    /// reached over SSH, never this computer's.
    pub fn machine(key: &str) -> Result<Self, NoTarget> {
        if !key.starts_with("ssh://") {
            return Err(NoTarget::NotSsh);
        }
        let address = SshAddress::parse(key).map_err(|_| NoTarget::Refused)?;
        Self::ssh(&address.destination, address.port).map_err(|_| NoTarget::Refused)
    }

    /// The `destination` and `port` of a registered machine's
    /// [`SshAddress`]. Beyond that address's own rules, only characters no
    /// shell reads: ssh configurations hand the host to one (`ProxyCommand`).
    pub fn ssh(destination: &str, port: Option<u16>) -> Result<Self, BadDestination> {
        let address = SshAddress {
            destination: destination.into(),
            port,
        };
        let (user, host) = match destination.split_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, destination),
        };
        let plain = |part: &str, more: &str| {
            part.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c) || more.contains(c))
        };
        if SshAddress::parse(&address.to_url()).as_ref() != Ok(&address)
            || !user.is_none_or(|user| plain(user, "+"))
            || !plain(host, ":%")
        {
            return Err(BadDestination);
        }
        Ok(Self::Ssh(SshTarget {
            destination: address.destination,
            port,
        }))
    }
}

/// Why a call to another machine's workflow service has no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// ssh could not connect or log in; its last line, if it said one. The
    /// request was not sent.
    Unreachable(String),
    /// Nothing of gentle-workflows is installed there. Not sent.
    NotInstalled,
    /// The service there is not running; why, as the bridge says. Not sent.
    NotRunning(String),
    /// The other end does not speak this bridge or service protocol; the
    /// bridge's number when its hello had one.
    Incompatible(Option<u64>),
    /// The request was sent and no usable answer came: it may have been done.
    Lost,
    /// Only a server reaches the machine, and none does now: it is not
    /// connected, or it relays no workflows. Not sent.
    NoServer,
    /// The request is over the service's limit. Not sent.
    TooLarge,
    /// Too many requests already wait for this machine. Not sent.
    Busy,
    /// The result is not what the method returns.
    Invalid,
    /// The service's own error.
    Service(String),
}

impl Failure {
    /// The request may have reached the service and been done.
    pub fn may_be_done(&self) -> bool {
        matches!(self, Self::Lost | Self::Invalid | Self::Incompatible(None))
    }
}

/// Whether two paths of another machine name the same folder as it spells
/// them: this computer never resolves or normalizes them.
pub fn same_remote_folder(a: &str, b: &str) -> bool {
    fn trimmed(path: &str) -> &str {
        match path.trim_end_matches('/') {
            "" => path,
            trimmed => trimmed,
        }
    }
    trimmed(a) == trimmed(b)
}

/// The remote command: the installed engine's bridge, exactly as the engine's
/// own CLI starts it (`packages/cli/ssh.ts`).
pub const BRIDGE_COMMAND: &str = concat!(
    r#"exec /bin/sh -c 'r="$HOME/.local/share/gentle-workflows"; "#,
    r#"[ -x "$r/current/bin/gentle-workflows" ] || { echo gw-not-installed >&2; exit 127; }; "#,
    r#"unset GENTLE_WORKFLOWS_HOST; export GENTLE_WORKFLOWS_HOME="$HOME/.gentle-workflows" PATH="$r/current/node/bin:$PATH" NODE_NO_WARNINGS=1; "#,
    r#"exec "$r/current/bin/gentle-workflows" bridge'"#,
);

/// The arguments of the system ssh. Never a prompt or a forwarding, host keys
/// as the person's configuration checks them, and a link that stopped
/// answering (after sleep) given up after half a minute.
pub fn ssh_arguments(target: &SshTarget) -> Vec<String> {
    let mut arguments: Vec<String> = [
        "-T",
        "-a",
        "-x",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=15",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "ServerAliveInterval=10",
        "-o",
        "ServerAliveCountMax=3",
    ]
    .map(String::from)
    .into();
    if let Some(port) = target.port {
        arguments.extend(["-p".into(), port.to_string()]);
    }
    arguments.extend([
        "--".into(),
        target.destination.clone(),
        BRIDGE_COMMAND.into(),
    ]);
    arguments
}

/// The line that sends a request, `id` both the bridge's and the service's,
/// within the limits of the service socket.
pub fn request_line(id: u64, method: &str, params: &Value) -> Result<String, Failure> {
    let request =
        json!({"jsonrpc":"2.0","v":1,"id":id,"method":method,"params":params}).to_string();
    let large = matches!(
        method,
        "templates.import" | "templates.publish" | "templates.validate"
    );
    if request.len() + 1 > if large { 512 } else { 128 } * 1024 {
        return Err(Failure::TooLarge);
    }
    Ok(format!("{{\"id\":{id},\"request\":{request}}}\n"))
}

/// The bridge's hello, or `None` for anything else a login prints.
pub fn greeting(line: &[u8]) -> Option<Result<(), Failure>> {
    let hello: Value = serde_json::from_slice(line).ok()?;
    let protocol = hello.get("bridge").filter(|p| p.is_number())?.as_u64();
    Some(match protocol {
        Some(1) => Ok(()),
        _ => Err(Failure::Incompatible(protocol)),
    })
}

/// Whether the hello says the bridge can watch its machine's runs.
pub fn offers_watch(line: &[u8]) -> bool {
    serde_json::from_slice::<Value>(line).is_ok_and(|hello| hello["watch"] == 1)
}

/// What a watching bridge says by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// The machine tells of its changes from now on: what was read before may
    /// be behind.
    Watching,
    /// Something of this run changed; `activity` is what only its snapshot
    /// shows.
    Changed { run: String, activity: bool },
    /// No more notes until another watch.
    Ended,
}

/// The watch a note line belongs to, and what it says, if anything this app
/// knows; `None` for any other line.
pub fn note(line: &[u8]) -> Option<(u64, Option<Note>)> {
    let line: Value = serde_json::from_slice(line).ok()?;
    let id = line["id"].as_u64()?;
    let event = line.get("event")?;
    let note = match event["run"].as_str() {
        _ if event["kind"] == "ended" => Some(Note::Ended),
        Some(run) => Some(Note::Changed {
            run: run.into(),
            activity: event["kind"] == "activity",
        }),
        None => None,
    };
    Some((id, note))
}

/// The bridge id an answer line is for, and what it says of that request.
pub fn answer(line: &[u8]) -> Option<(u64, Result<Value, Failure>)> {
    let mut reply: Value = serde_json::from_slice(line).ok()?;
    let id = reply["id"].as_u64()?;
    let response = reply.get_mut("response")?;
    let code = response["error"]["code"].as_i64();
    let message = response["error"]["message"].as_str();
    let result = match code {
        Some(-32001) => Err(Failure::NotRunning(one_line(message.unwrap_or_default()))),
        Some(-32002) => Err(Failure::Lost),
        Some(-32003) => Err(Failure::TooLarge),
        _ if response["v"] != 1 || response["jsonrpc"] != "2.0" || code == Some(-32600) => {
            Err(Failure::Incompatible(None))
        }
        _ if response["id"] != id => Err(Failure::Lost),
        _ => match message {
            Some(message) => Err(Failure::Service(message.into())),
            None => response
                .get_mut("result")
                .map(Value::take)
                .ok_or(Failure::Lost),
        },
    };
    Some((id, result))
}

/// Why ssh ended with no hello, from what it and the remote shell said.
pub fn ended_before_greeting(said: &str) -> Failure {
    if said.lines().any(|line| line.trim() == "gw-not-installed") {
        return Failure::NotInstalled;
    }
    let last = said.lines().rev().find(|line| !line.trim().is_empty());
    Failure::Unreachable(one_line(last.unwrap_or_default()))
}

/// What another machine said, on one short line, without characters that
/// could rewrite a terminal or reorder the text.
fn one_line(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| match c {
            '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' => ' ',
            '\u{2066}'..='\u{2069}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let extra = line.chars().count().saturating_sub(300);
    line.chars().skip(extra).collect()
}
