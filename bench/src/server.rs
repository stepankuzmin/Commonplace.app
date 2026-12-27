//! An AI provider on this Mac that writes a long answer at a steady pace, faster than real ones do.

use crate::{app::now, canvases::answer};
use anyhow::Result;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    time::Duration,
};

/// 1,600 characters per second.
const PIECE: usize = 24;
const PAUSE: Duration = Duration::from_millis(15);

pub struct Server {
    pub address: String,
    /// When the last answer started and ended.
    times: Arc<Mutex<(Option<f64>, Option<f64>)>>,
}

impl Server {
    pub fn start() -> Result<Server> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = format!("http://{}/v1", listener.local_addr()?);
        let times = Arc::new(Mutex::new((None, None)));
        let shared = times.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                *shared.lock().expect("no thread panics with it") = (Some(now()), None);
                // The app may close the connection early. Then the benchmark finds no end and says so.
                if write_answer(stream).is_ok() {
                    shared.lock().expect("no thread panics with it").1 = Some(now());
                }
            }
        });
        Ok(Server { address, times })
    }

    pub fn forget(&self) {
        *self.times.lock().expect("no thread panics with it") = (None, None);
    }

    pub fn times(&self) -> (Option<f64>, Option<f64>) {
        *self.times.lock().expect("no thread panics with it")
    }
}

fn write_answer(mut stream: TcpStream) -> Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse()?;
        }
        if line.trim().is_empty() {
            break;
        }
    }
    reader.read_exact(&mut vec![0; length])?;
    stream.set_nodelay(true)?;
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")?;
    let text = format!("TITLE: A long answer\n\n{}{}{}", answer("one"), answer("two"), answer("three"));
    for piece in text.as_bytes().chunks(PIECE) {
        let piece = std::str::from_utf8(piece)?;
        write!(stream, "data: {}\n\n", serde_json::json!({ "choices": [{ "delta": { "content": piece } }] }))?;
        std::thread::sleep(PAUSE);
    }
    write!(stream, "data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n")?;
    Ok(())
}
