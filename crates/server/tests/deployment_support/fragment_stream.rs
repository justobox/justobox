use std::{
    io::Write,
    net::TcpStream,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

pub struct FragmentStream {
    stop: Arc<AtomicBool>,
    writer: Option<std::thread::JoinHandle<()>>,
}

impl FragmentStream {
    pub fn start(stream: &TcpStream) -> Self {
        let mut sender = stream.try_clone().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let writer_stop = Arc::clone(&stop);
        let writer = std::thread::spawn(move || {
            sender.write_all(&[0x01, 0x80, 0, 0, 0, 0]).unwrap();
            let deadline = Instant::now() + Duration::from_secs(12);
            while !writer_stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                if sender.write_all(&[0x00, 0x80, 0, 0, 0, 0]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        Self {
            stop,
            writer: Some(writer),
        }
    }
}

impl Drop for FragmentStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.writer.take().unwrap().join().unwrap();
    }
}
