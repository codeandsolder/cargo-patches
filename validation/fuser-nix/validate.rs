pub use fuser::Filesystem;

#[cfg(test)]
mod tests {
    use fuser::{Config, FileAttr, FileHandle, FileType, INodeNo, ReplyAttr, Request, Session};
    use std::{
        fs, io,
        sync::mpsc,
        thread,
        time::{Duration, SystemTime},
    };

    struct RootFs(mpsc::Sender<()>);
    impl super::Filesystem for RootFs {
        fn getattr(&self, _: &Request, ino: INodeNo, _: Option<FileHandle>, reply: ReplyAttr) {
            let now = SystemTime::UNIX_EPOCH;
            reply.attr(
                &Duration::ZERO,
                &FileAttr {
                    ino,
                    size: 0,
                    blocks: 0,
                    atime: now,
                    mtime: now,
                    ctime: now,
                    crtime: now,
                    kind: FileType::Directory,
                    perm: 0o755,
                    nlink: 2,
                    uid: 0,
                    gid: 0,
                    rdev: 0,
                    blksize: 4096,
                    flags: 0,
                },
            );
        }
        fn destroy(&mut self) {
            let _ = self.0.send(());
        }
    }

    #[test]
    fn shutdown_releases_session_while_mount_is_still_referenced() -> io::Result<()> {
        for (threads, clone_fd) in [(1, false), (4, false), (4, true)] {
            let root = std::env::current_dir()?.join(format!(
                "fuse-shutdown-{}-{threads}-{clone_fd}",
                std::process::id()
            ));
            fs::create_dir(&root)?;
            let (destroyed, destroy_seen) = mpsc::channel();
            let mut config = Config::default();
            config.n_threads = Some(threads);
            config.clone_fd = clone_fd;
            let session = Session::new(RootFs(destroyed), &root, &config)?;
            let (reader, writer) = io::pipe()?;
            let (done, completion) = mpsc::channel();
            let service = thread::spawn(move || {
                let result = session.run_until(reader.into());
                let _ = done.send(result);
            });
            // A directory descriptor keeps a lazy-unmounted connection live,
            // just like a foreign mount namespace holding a cloned mount.
            let retained = fs::File::open(&root)?;
            drop(writer);
            let result = completion.recv_timeout(Duration::from_secs(3));
            let destroyed = destroy_seen.try_recv();
            // Release the external reference even on a failed assertion, so
            // teardown of a broken session does not block the test runner.
            drop(retained);
            service.join().expect("FUSE service panicked");
            fs::remove_dir(&root)?;
            result.expect("FUSE service waited on external mount reference")?;
            destroyed.expect("filesystem was not destroyed before shutdown completed");
        }
        Ok(())
    }

    #[test]
    fn detached_unmount_ownership_outlives_event_loop() -> io::Result<()> {
        let root =
            std::env::current_dir()?.join(format!("fuse-unmount-owner-{}", std::process::id()));
        fs::create_dir(&root)?;
        let (destroyed, destroy_seen) = mpsc::channel();
        let mut session = Session::new(RootFs(destroyed), &root, &Config::default())?;
        let mut unmounter = session.take_unmounter();
        let (reader, writer) = io::pipe()?;
        let service = thread::spawn(move || session.run_until(reader.into()));
        drop(writer);
        let result = service.join().expect("FUSE service panicked");
        let destroyed = destroy_seen.try_recv();
        let still_mounted = fs::remove_dir(&root);
        unmounter.unmount()?;
        fs::remove_dir(&root)?;
        result?;
        destroyed.expect("filesystem not destroyed");
        assert_eq!(
            still_mounted
                .expect_err("session unmounted externally owned mount")
                .kind(),
            io::ErrorKind::ResourceBusy
        );
        Ok(())
    }
}
