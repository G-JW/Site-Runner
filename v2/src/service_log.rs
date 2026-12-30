// Only stable lifecycle markers. Never serialize requests, credentials, URLs or errors.
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
pub enum Event {
    Start,
    Wake,
    DeliveryFailed,
    ChannelsPaused,
    CycleFailed,
    Stop,
}

pub fn record(root: &Path, event: Event) {
    if append(root, crate::runner::now(), event, 10 * 1024 * 1024).is_err() {
        eprintln!("无法写入服务日志");
    }
}

fn size(path: &Path) -> io::Result<Option<u64>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.nlink() != 1 {
                    return Err(io::Error::other("linked log"));
                }
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err(io::Error::other("reparse point"));
                }
            }
            Ok(Some(meta.len()))
        }
        Ok(_) => Err(io::Error::other("invalid log")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn append(root: &Path, ts: i64, event: Event, limit: u64) -> io::Result<()> {
    let name = match event {
        Event::Start => "start",
        Event::Stop => "stop",
        Event::Wake => "wake",
        Event::CycleFailed => "cycle_failed",
        Event::DeliveryFailed => "delivery_failed",
        Event::ChannelsPaused => "channels_paused",
    };
    let line = format!("{ts} {name}\n");
    let files = [
        "service.log",
        "service.log.1",
        "service.log.2",
        "service.log.3",
    ]
    .map(|name| root.join(name));
    let mut current = size(&files[0])?;
    if current.is_some_and(|n| n + line.len() as u64 > limit) {
        let present = [
            true,
            size(&files[1])?.is_some(),
            size(&files[2])?.is_some(),
            size(&files[3])?.is_some(),
        ];
        if present[3] {
            fs::remove_file(&files[3])?;
        }
        for i in (0..3).rev() {
            if present[i] {
                fs::rename(&files[i], &files[i + 1])?;
            }
        }
        current = None;
    }
    let mut opts = fs::OpenOptions::new();
    opts.append(true).create_new(current.is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000);
    }
    let mut f = opts.open(&files[0])?;
    f.write_all(line.as_bytes())
}
