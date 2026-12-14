//! Private, sequential pipe protocol. Transfer data is never an argv value,
//! an encoded JSON field, a named staging file or part of an error string.
use super::{
    process::Cancel,
    transport::{Job, Reply, Request},
};
use anyhow::{Context, Result, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    sync::mpsc::{Receiver, sync_channel},
    thread,
};

pub(super) fn read<T: DeserializeOwned>(input: &mut impl BufRead) -> Result<Option<T>> {
    const LIMIT: u64 = 128 * 1024;
    let mut line = Vec::new();
    if input.take(LIMIT + 1).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    ensure!(
        line.len() <= LIMIT as usize && line.ends_with(b"\n"),
        "设备请求头过长或未完成。"
    );
    Ok(Some(
        serde_json::from_slice(&line).context("设备请求格式无效。")?,
    ))
}
fn request(input: &mut impl BufRead) -> Result<Option<Job>> {
    let Some(request) = read::<Request>(input)? else {
        return Ok(None);
    };
    ensure!(request.bytes <= 8 * 1024 * 1024, "设备请求数据过长。");
    let mut payload = vec![0; request.bytes];
    input.read_exact(&mut payload)?;
    Ok(Some(Job { request, payload }))
}

pub(super) fn incoming(cancel: Cancel) -> Receiver<Job> {
    let (tx, rx) = sync_channel(0);
    thread::spawn(move || {
        let stdin = io::stdin();
        let mut input = stdin.lock();
        loop {
            match request(&mut input) {
                Ok(Some(job)) => {
                    if tx.send(job).is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    eprintln!("{error:#}");
                    break;
                }
            }
        }
        cancel.stop();
    });
    rx
}

pub(super) fn send(
    out: &mut impl Write,
    header: Value,
    body: &[u8],
    diagnostic: &[u8],
) -> Result<()> {
    serde_json::to_writer(&mut *out, &header)?;
    out.write_all(b"\n")?;
    out.write_all(body)?;
    out.write_all(diagnostic)?;
    out.flush()?;
    Ok(())
}
pub(super) fn respond(out: &mut impl Write, reply: Reply) -> Result<()> {
    match reply {
        Reply::Expired => send(out, json!({"timeout":true}), &[], &[]),
        Reply::Done(result) => send(
            out,
            json!({"code":result.status.code().unwrap_or(-1),"out":result.stdout.len(),"err":result.stderr.len()}),
            &result.stdout,
            &result.stderr,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn reads_one_frame_without_eating_the_next() {
        let mut wire=Cursor::new(b"{\"args\":[\"shell\"],\"timeout\":1,\"bytes\":3}\n\xff\n\0{\"args\":[\"shell\"],\"timeout\":2}\n");
        assert_eq!(request(&mut wire).unwrap().unwrap().payload, [255, 10, 0]);
        assert_eq!(request(&mut wire).unwrap().unwrap().request.timeout, 2);
        assert!(request(&mut wire).unwrap().is_none());
    }
    #[test]
    fn rejects_truncation_length_overflow_and_foreign_fields() {
        for text in [
            r#"{"args":[],"timeout":1,"bytes":3}"#,
            r#"{"args":[],"timeout":1,"bytes":8500000}"#,
            r#"{"args":[],"timeout":1,"serial":"other"}"#,
        ] {
            assert!(request(&mut Cursor::new(format!("{text}\n"))).is_err());
        }
        assert!(request(&mut Cursor::new(vec![b' '; 131073])).is_err())
    }
}
