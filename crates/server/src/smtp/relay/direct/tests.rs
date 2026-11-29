use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
};

fn answer(socket: &mut TcpStream, record_type: u8, data: &[u8]) {
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut size = [0; 2];
    socket.read_exact(&mut size).unwrap();
    let mut query = vec![0; u16::from_be_bytes(size).into()];
    socket.read_exact(&mut query).unwrap();
    let mut end = 12;
    while query[end] != 0 {
        end += usize::from(query[end]) + 1;
    }
    end += 5;
    assert_eq!(query[end - 3], record_type);
    let mut response = query[..2].to_vec();
    response.extend_from_slice(&[0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]);
    response.extend_from_slice(&query[12..end]);
    response.extend_from_slice(&[0xc0, 0x0c, 0, record_type, 0, 1, 0, 0, 0, 60]);
    response.extend_from_slice(&(data.len() as u16).to_be_bytes());
    response.extend_from_slice(data);
    socket
        .write_all(&(response.len() as u16).to_be_bytes())
        .unwrap();
    socket.write_all(&response).unwrap();
}

fn route(mx: &'static [u8], ip: Option<[u8; 4]>) -> Result<Option<Destination>, Error> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let dns = listener.local_addr().unwrap();
    let worker = std::thread::spawn(move || {
        let mut socket = super::super::accept_test_socket(listener);
        answer(&mut socket, 15, mx);
        if let Some(ip) = ip {
            answer(&mut socket, 1, &ip);
        }
    });
    let config = Config {
        dns,
        ehlo: "mail.sender.test".into(),
        tls: Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(rustls::RootCertStore::empty())
                .with_no_client_auth(),
        ),
    };
    let result = config.route("recipient.test");
    worker.join().unwrap();
    result
}

const MX: &[u8] = b"\0\x0a\x04mail\x09recipient\x04test\0";

#[test]
fn public_mail_exchanger_is_selected_at_port_25() {
    let (name, address) = route(MX, Some([93, 184, 216, 34])).unwrap().unwrap();
    assert_eq!(name.to_str(), "mail.recipient.test");
    assert_eq!(address, "93.184.216.34:25".parse().unwrap());
}

#[test]
fn private_mail_exchanger_is_rejected_before_connecting() {
    assert!(route(MX, Some([10, 1, 2, 3])).is_err());
}

#[test]
fn null_mail_exchanger_reports_nonacceptance() {
    assert!(route(b"\0\0\0", None).unwrap().is_none());
}
