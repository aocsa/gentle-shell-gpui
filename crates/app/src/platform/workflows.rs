//! Local workflow protocol. Called only from the background executor.
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum Error {
    Invalid,
    #[cfg(not(unix))]
    Unsupported,
    #[cfg(unix)]
    Offline,
    #[cfg(unix)]
    Version,
    #[cfg(unix)]
    Unsafe,
    #[cfg(unix)]
    Service(String),
}

#[cfg(not(unix))]
pub fn call<T>(_: &str, _: Value) -> Result<T, Error> {
    Err(Error::Unsupported)
}

#[cfg(unix)]
pub fn call<T: serde::de::DeserializeOwned>(method: &str, params: Value) -> Result<T, Error> {
    let home = std::env::var_os("GENTLE_WORKFLOWS_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|p| p.join(".gentle-workflows")))
        .ok_or(Error::Offline)?;
    serde_json::from_value(unix::send(&home, method, params)?).map_err(|_| Error::Invalid)
}

#[cfg(unix)]
mod unix {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    };
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    impl From<std::io::Error> for Error {
        fn from(err: std::io::Error) -> Self {
            use std::io::ErrorKind::*;
            match err.kind() {
                NotFound | ConnectionRefused => Self::Offline,
                _ => Self::Invalid,
            }
        }
    }

    pub(super) fn send(home: &Path, method: &str, params: Value) -> Result<Value, Error> {
        static ID: AtomicU64 = AtomicU64::new(1);
        let id = ID.fetch_add(1, Ordering::Relaxed);
        let request = json!({"jsonrpc":"2.0","v":1,"id":id,"method":method,"params":params});
        let line = format!("{request}\n");
        if line.len() > 128 * 1024 {
            return Err(Error::Invalid);
        }
        // SAFETY: geteuid takes no arguments and has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let dir = home.symlink_metadata()?;
        if !dir.is_dir() || dir.uid() != uid || dir.mode() & 0o7777 != 0o700 {
            return Err(Error::Unsafe);
        }
        let path = home.join("workflow.sock");
        let socket = path.symlink_metadata()?;
        if !socket.file_type().is_socket() || socket.uid() != uid {
            return Err(Error::Unsafe);
        }
        let mut stream = UnixStream::connect(path)?;
        let timeout = Some(Duration::from_secs(15));
        stream.set_write_timeout(timeout)?;
        stream.set_read_timeout(timeout)?;
        stream.write_all(line.as_bytes())?;
        let mut bytes = Vec::new();
        BufReader::new(stream)
            .take(64 << 20)
            .read_until(b'\n', &mut bytes)?;
        if bytes.last() != Some(&b'\n') {
            return Err(Error::Invalid);
        }
        let mut reply: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        if reply["v"] != 1 || reply["jsonrpc"] != "2.0" || reply["error"]["code"] == -32600 {
            return Err(Error::Version);
        }
        if reply["id"] != id {
            return Err(Error::Invalid);
        }
        if let Some(message) = reply["error"]["message"].as_str() {
            return Err(Error::Service(message.into()));
        }
        reply
            .get_mut("result")
            .map(Value::take)
            .ok_or(Error::Invalid)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::{fs::PermissionsExt, net::UnixListener};

        #[test]
        fn private_socket_checks_framing_id_and_version() {
            use std::os::unix::fs::DirBuilderExt;
            let path = std::path::PathBuf::from(format!("/tmp/gw-{}", std::process::id()));
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .unwrap();
            let dir = crate::TestDir(path);
            let socket = dir.0.join("workflow.sock");
            let listener = UnixListener::bind(&socket).unwrap();
            let server = std::thread::spawn(move || {
                for (version, delta) in [(1, 0), (2, 0), (1, 1)] {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut line = String::new();
                    BufReader::new(&stream).read_line(&mut line).unwrap();
                    let request: Value = serde_json::from_str(&line).unwrap();
                    let id = request["id"].as_u64().unwrap();
                    assert_eq!(
                        request,
                        json!({"jsonrpc":"2.0","v":1,"id":id,"method":"runs.list","params":{}})
                    );
                    writeln!(
                        stream,
                        "{}",
                        json!({"jsonrpc":"2.0","v":version,"id":id+delta,"result":[]})
                    )
                    .unwrap();
                }
            });
            let call = || send(&dir.0, "runs.list", json!({}));
            assert_eq!(call(), Ok(json!([])));
            assert_eq!(call(), Err(Error::Version));
            assert_eq!(call(), Err(Error::Invalid));
            server.join().unwrap();
            std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(call(), Err(Error::Unsafe));
        }
    }
}
