use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc, Mutex};

/// Fixed workers and a bounded socket queue; excess connections are closed.
pub fn serve(
    listener: TcpListener,
    handler: impl Fn(TcpStream) + Send + Sync + 'static,
) -> std::io::Result<()> {
    let handler = Arc::new(handler);
    let (sender, receiver) = mpsc::sync_channel::<TcpStream>(16);
    let receiver = Arc::new(Mutex::new(receiver));
    for _ in 0..4 {
        let receiver = Arc::clone(&receiver);
        let handler = Arc::clone(&handler);
        std::thread::spawn(move || loop {
            let stream = receiver.lock().expect("worker queue poisoned").recv();
            match stream {
                Ok(stream) => handler(stream),
                Err(_) => break,
            }
        });
    }
    for stream in listener.incoming() {
        let _ = sender.try_send(stream?);
    }
    Ok(())
}
