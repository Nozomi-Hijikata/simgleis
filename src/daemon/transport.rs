//! The macOS runtime uses a filesystem socket with kernel peer credentials.
//! Linux simulator doubles run in sandboxes without filesystem socket support.
#[cfg(not(target_os = "linux"))]
pub use tokio::net::UnixStream as Stream;
#[cfg(not(target_os = "linux"))]
pub async fn connect(path: &std::path::Path) -> std::io::Result<Stream> {
    Stream::connect(path).await
}

#[cfg(not(target_os = "linux"))]
pub struct Listener(tokio::net::UnixListener);
#[cfg(not(target_os = "linux"))]
impl Listener {
    pub async fn bind(path: &std::path::Path) -> std::io::Result<Self> {
        Ok(Self(tokio::net::UnixListener::bind(path)?))
    }
    pub async fn accept(&self) -> std::io::Result<(Stream, u32)> {
        let (socket, _) = self.0.accept().await?;
        let uid = socket.peer_cred()?.uid();
        Ok((socket, uid))
    }
}
#[cfg(not(target_os = "linux"))]
pub async fn identify(_: &mut Stream, uid: u32) -> anyhow::Result<()> {
    // SAFETY: geteuid takes no arguments.
    anyhow::ensure!(uid == unsafe { libc::geteuid() }, "different runtime user");
    Ok(())
}

#[cfg(target_os = "linux")]
pub use doubles::*;
#[cfg(target_os = "linux")]
mod doubles {
    use std::{io, path::Path};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    pub use tokio::net::TcpStream as Stream;
    type Key = [u8; 16];
    pub struct Listener(tokio::net::TcpListener, Key, Key);
    impl Listener {
        pub async fn bind(path: &Path) -> anyhow::Result<Self> {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
            let client = *uuid::Uuid::new_v4().as_bytes();
            let server = *uuid::Uuid::new_v4().as_bytes();
            crate::atomic::write(path, &(listener.local_addr()?.port(), client, server))?;
            Ok(Self(listener, client, server))
        }
        pub async fn accept(&self) -> io::Result<(Stream, (Key, Key))> {
            let (s, _) = self.0.accept().await?;
            Ok((s, (self.1, self.2)))
        }
    }
    pub async fn connect(path: &Path) -> io::Result<Stream> {
        let (port, client, server): (u16, Key, Key) =
            serde_json::from_slice(&std::fs::read(path)?)?;
        let mut s = Stream::connect(("127.0.0.1", port)).await?;
        s.set_nodelay(true)?;
        s.write_all(&client).await?;
        let mut actual = [0; 16];
        tokio::time::timeout(std::time::Duration::from_secs(2), s.read_exact(&mut actual))
            .await??;
        if server != actual {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(s)
    }
    pub async fn identify(s: &mut Stream, (client, server): (Key, Key)) -> anyhow::Result<()> {
        s.set_nodelay(true)?;
        let mut actual = [0; 16];
        s.read_exact(&mut actual).await?;
        anyhow::ensure!(client == actual, "different runtime user");
        s.write_all(&server).await?;
        Ok(())
    }
}
