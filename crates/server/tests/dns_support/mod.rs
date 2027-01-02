use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct Server {
    address: SocketAddr,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(records: Vec<String>, code: u8) -> Self {
        Self::respond(move |query| response(query, &records, code))
    }

    #[allow(dead_code)]
    pub fn lifecycle(records: Vec<String>) -> Self {
        Self::respond(move |query| txt_response(query, &records, 0).0)
    }

    pub fn mx(records: Vec<(u16, &'static [u8])>) -> Self {
        Self::respond(move |query| {
            let mut answer = query[..2].to_vec();
            answer.extend_from_slice(&[0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0]);
            answer.extend_from_slice(&query[12..32]);
            answer[6..8].copy_from_slice(&(records.len() as u16).to_be_bytes());
            for (preference, exchange) in records {
                answer.extend_from_slice(b"\xc0\x0c\0\x0f\0\x01\0\0\0\x3c");
                answer.extend_from_slice(&(2 + exchange.len() as u16).to_be_bytes());
                answer.extend_from_slice(&preference.to_be_bytes());
                answer.extend_from_slice(exchange);
            }
            answer
        })
    }

    pub fn alias(record: String) -> Self {
        Self::respond(move |query| alias_response(query, &record))
    }

    pub fn two_hops(record: String) -> Self {
        Self::respond(move |query| two_hop_response(query, &record))
    }

    pub fn conflicting_aliases(record: String) -> Self {
        Self::respond(move |query| {
            let mut answer = alias_response(query, &record);
            answer[7] = 3;
            answer.extend(alias_record(b"\xc0\x0c", b"\x05other\x07example\x04test\0"));
            answer
        })
    }

    pub fn alias_with_txt(record: String) -> Self {
        Self::respond(move |query| {
            let end = response(query, &[], 0).len();
            let mut answer = alias_response(query, &record);
            answer[7] = 3;
            answer.extend_from_slice(&response(query, &[record], 0)[end..]);
            answer
        })
    }

    pub fn unrelated(record: String, correct_record: String, in_authority: bool) -> Self {
        Self::respond(move |query| {
            unrelated_response(query, &record, &correct_record, in_authority)
        })
    }

    pub fn malformed() -> Self {
        Self::respond(|_| vec![0])
    }

    pub fn wrong_class(record: String) -> Self {
        Self::respond(move |query| {
            let question_end = response(query, &[], 0).len();
            let mut answer = response(query, &[record, "v=DKIM1; p=".into()], 0);
            answer[question_end + 4..question_end + 6].copy_from_slice(&3_u16.to_be_bytes());
            answer
        })
    }

    pub fn unresponsive() -> Self {
        Self::respond(|_| {
            thread::sleep(Duration::from_secs(7));
            Vec::new()
        })
    }

    fn respond(reply: impl FnOnce(&[u8]) -> Vec<u8> + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let Some(query) = read_query(&mut stream) else {
                return;
            };
            let answer = reply(&query);
            let _ = stream.write_all(&(answer.len() as u16).to_be_bytes());
            let _ = stream.write_all(&answer);
        });
        Self {
            address,
            worker: Some(worker),
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Wake a fixture that was never queried, including on assertion failure.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_millis(100));
        self.worker.take().unwrap().join().unwrap();
    }
}

fn read_query(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut length = [0; 2];
    stream.read_exact(&mut length).ok()?;
    let mut query = vec![0; u16::from_be_bytes(length) as usize];
    stream.read_exact(&mut query).ok()?;
    Some(query)
}

fn response(query: &[u8], records: &[String], code: u8) -> Vec<u8> {
    let (answer, end) = txt_response(query, records, code);
    assert_eq!(
        &query[12..end],
        b"\x07nov2026\x0a_domainkey\x07example\x04test\0\0\x10\0\x01"
    );
    answer
}

fn txt_response(query: &[u8], records: &[String], code: u8) -> (Vec<u8>, usize) {
    let mut answer = query[..2].to_vec();
    answer.extend_from_slice(&[0x81, 0x80 | code, 0, 1]);
    answer.extend_from_slice(&(records.len() as u16).to_be_bytes());
    answer.extend_from_slice(&[0; 4]);
    // Copy the question, excluding any EDNS additional record.
    let mut end = 12;
    while query[end] != 0 {
        end += 1 + usize::from(query[end]);
    }
    end += 5;
    answer.extend_from_slice(&query[12..end]);
    for record in records {
        let mut data = Vec::new();
        for chunk in record.as_bytes().chunks(200) {
            data.push(chunk.len() as u8);
            data.extend_from_slice(chunk);
        }
        answer.extend_from_slice(&[0xc0, 0x0c, 0, 16, 0, 1, 0, 0, 0, 60]);
        answer.extend_from_slice(&(data.len() as u16).to_be_bytes());
        answer.extend(data);
    }
    (answer, end)
}

fn alias_response(query: &[u8], record: &str) -> Vec<u8> {
    let mut answer = response(query, &[], 0);
    let question_end = answer.len();
    answer[7] = 2;
    let alias = b"\x06target\x07example\x04test\0";
    answer.extend(alias_record(b"\xc0\x0c", alias));
    let txt = response(query, &[record.into()], 0);
    answer.extend_from_slice(alias);
    answer.extend_from_slice(&txt[question_end + 2..]);
    answer
}

fn alias_record(owner: &[u8], target: &[u8]) -> Vec<u8> {
    let mut record = owner.to_vec();
    record.extend_from_slice(&[0, 5, 0, 1, 0, 0, 0, 60]);
    record.extend_from_slice(&(target.len() as u16).to_be_bytes());
    record.extend_from_slice(target);
    record
}

fn two_hop_response(query: &[u8], record: &str) -> Vec<u8> {
    let mut answer = response(query, &[], 0);
    let end = answer.len();
    answer[7] = 3;
    let intermediate = b"\x06middle\x07example\x04test\0";
    let terminal = b"\x05final\x07example\x04test\0";
    answer.extend(alias_record(b"\xc0\x0c", intermediate));
    answer.extend(alias_record(intermediate, terminal));
    answer.extend_from_slice(terminal);
    answer.extend_from_slice(&response(query, &[record.into()], 0)[end + 2..]);
    answer
}

fn unrelated_response(query: &[u8], record: &str, correct: &str, in_authority: bool) -> Vec<u8> {
    let mut answer = response(query, &[], 0);
    let question_end = answer.len();
    answer[7] = if in_authority { 1 } else { 2 };
    answer[9] = u8::from(in_authority);
    let unrelated = response(query, &[record.into()], 0);
    answer.extend_from_slice(b"\x05other\x07example\x04test\0");
    answer.extend_from_slice(&unrelated[question_end + 2..]);
    let correct = response(query, &[correct.into()], 0);
    answer.extend_from_slice(&correct[question_end..]);
    answer
}
