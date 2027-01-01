//! In-memory server speaking the Urutau Sync service protocol (urutau-sync/api), for tests: the
//! HTTP transport, the store and the app service can run end to end without the network.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tiny_http::{Header, Method, Request, Response, Server};

#[derive(Default)]
struct Account {
    auth_hash: String,
    key_file: Value,
    active: bool,
    generation: u64,
    batches: BTreeMap<(String, u64), String>,
    /// As received, with the id given and whether the code was used.
    readers: Vec<(String, Value, bool)>,
}

#[derive(Default)]
struct State {
    accounts: HashMap<String, Account>,
    page: usize,
    web_app: bool,
}

pub struct TestServer {
    pub url: String,
    state: Arc<Mutex<State>>,
    server: Arc<Server>,
    thread: Option<JoinHandle<()>>,
}

impl TestServer {
    /// Starts on a free local port. New accounts start active (as if paid).
    pub fn start() -> Self {
        let server = Arc::new(Server::http("127.0.0.1:0").expect("test server"));
        let port = server.server_addr().to_ip().expect("ip").port();
        let state = Arc::new(Mutex::new(State {
            page: 200,
            ..Default::default()
        }));
        let (s, st) = (server.clone(), state.clone());
        let thread = std::thread::spawn(move || {
            for req in s.incoming_requests() {
                handle(&st, req);
            }
        });
        TestServer {
            url: format!("http://127.0.0.1:{port}"),
            state,
            server,
            thread: Some(thread),
        }
    }

    pub fn set_active(&self, number: &str, active: bool) {
        if let Some(a) = self.state.lock().unwrap().accounts.get_mut(number) {
            a.active = active;
        }
    }

    /// What the service does to the data of a subscription long expired.
    pub fn erase_batches(&self, number: &str) {
        if let Some(a) = self.state.lock().unwrap().accounts.get_mut(number) {
            a.batches.clear();
            a.generation += 1;
        }
    }

    /// Opens the web app to the public.
    pub fn open_web_app(&self) {
        self.state.lock().unwrap().web_app = true;
    }

    /// What a phone with the code does: takes the sealed part, once.
    pub fn claim(&self, link_id: &str) -> Option<String> {
        let mut st = self.state.lock().unwrap();
        let r = st
            .accounts
            .values_mut()
            .flat_map(|a| &mut a.readers)
            .find(|r| !r.2 && r.1["linkHash"] == hex_sha256(link_id))?;
        r.2 = true;
        r.1["sealed"].as_str().map(str::to_string)
    }

    /// Batches per read page.
    pub fn set_page(&self, n: usize) {
        self.state.lock().unwrap().page = n;
    }

    /// Everything stored, as text: to check that nothing readable reaches the service.
    pub fn dump(&self) -> String {
        let st = self.state.lock().unwrap();
        st.accounts
            .values()
            .map(|a| format!("{} {:?} {:?}", a.key_file, a.batches, a.readers))
            .collect()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.server.unblock();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn reply(req: Request, status: u16, body: Value) {
    let header = Header::from_bytes("content-type", "application/json").unwrap();
    let _ = req.respond(
        Response::from_string(body.to_string())
            .with_status_code(status)
            .with_header(header),
    );
}

fn err(req: Request, status: u16, code: &str) {
    reply(
        req,
        status,
        json!({ "error": { "code": code, "message": code } }),
    );
}

fn hex_sha256(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn handle(state: &Mutex<State>, mut req: Request) {
    let mut body = String::new();
    let _ = req.as_reader().read_to_string(&mut body);
    let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let token = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("authorization"))
        .and_then(|h| h.value.as_str().strip_prefix("Urutau ").map(str::to_string));
    let path: Vec<String> = req
        .url()
        .trim_start_matches('/')
        .split('/')
        .map(str::to_string)
        .collect();
    let parts: Vec<&str> = path.iter().map(String::as_str).collect();
    let mut st = state.lock().unwrap();
    let page = st.page;
    let method = req.method().clone();

    match (method, parts.as_slice()) {
        (Method::Post, ["v1", "accounts"]) => {
            let number = body["number"].as_str().unwrap_or_default().to_string();
            if st.accounts.contains_key(&number) {
                return err(req, 409, "account_exists");
            }
            st.accounts.insert(
                number.clone(),
                Account {
                    auth_hash: body["authHash"].as_str().unwrap_or_default().into(),
                    key_file: body["keyFile"].clone(),
                    active: true,
                    generation: 0,
                    batches: BTreeMap::new(),
                    readers: vec![],
                },
            );
            reply(
                req,
                201,
                json!({ "number": number, "paidUntil": null, "active": true }),
            )
        }
        (Method::Get, ["v1", "web-app"]) => {
            let available = st.web_app;
            reply(req, 200, json!({ "available": available }))
        }
        (Method::Get, ["v1", "accounts", n, "keyfile"]) => match st.accounts.get(*n) {
            Some(a) => {
                let kf = a.key_file.clone();
                reply(req, 200, json!({ "keyFile": kf }))
            }
            None => err(req, 404, "not_found"),
        },
        (method, ["v1", "accounts", n, rest @ ..]) => {
            let n = n.to_string();
            let rest: Vec<String> = rest.iter().map(|s| s.to_string()).collect();
            let ok = match (st.accounts.get(&n), &token) {
                (Some(a), Some(t)) => a.auth_hash == hex_sha256(t),
                _ => false,
            };
            if !ok {
                return err(req, 401, "unauthorized");
            }
            let acc = st.accounts.get_mut(&n).unwrap();
            let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
            match (method, rest.as_slice()) {
                (Method::Get, []) => {
                    let size: usize = acc.batches.values().map(String::len).sum();
                    let active = acc.active;
                    reply(
                        req,
                        200,
                        json!({ "number": n, "paidUntil": null, "active": active,
                                "storageBytes": size, "quotaBytes": 100 * 1024 * 1024 }),
                    )
                }
                (Method::Delete, []) => {
                    st.accounts.remove(&n);
                    reply(req, 200, json!({ "deleted": true }))
                }
                (Method::Get, ["devices", d, "next"]) => {
                    let next = acc
                        .batches
                        .keys()
                        .filter(|(dev, _)| dev == d)
                        .map(|(_, s)| s + 1)
                        .max()
                        .unwrap_or(0);
                    reply(req, 200, json!({ "seq": next }))
                }
                (Method::Get, ["readers"]) => {
                    let list: Vec<Value> = acc
                        .readers
                        .iter()
                        .filter(|r| r.2)
                        .map(|r| {
                            json!({ "id": r.0, "platform": "iphone",
                                    "linkedAt": "2027-01-01T00:00:00.000Z", "lastSeenAt": null })
                        })
                        .collect();
                    reply(req, 200, json!({ "readers": list }))
                }
                (Method::Delete, ["readers", id]) => {
                    acc.readers.retain(|r| r.0 != *id);
                    reply(req, 200, json!({ "deleted": true }))
                }
                (Method::Post, ["readers"]) if acc.active => {
                    acc.readers.retain(|r| r.2);
                    if acc.readers.len() >= 10 {
                        return err(req, 409, "too_many_readers");
                    }
                    let id = format!("reader-{}", acc.readers.len());
                    acc.readers.push((id.clone(), body, false));
                    reply(req, 201, json!({ "id": id, "expiresIn": 180 }))
                }
                (_, ["batches" | "readers", ..]) if !acc.active => err(req, 402, "inactive"),
                (Method::Post, ["batches"]) => {
                    let device = body["device"].as_str().unwrap_or_default().to_string();
                    let seq = body["seq"].as_u64().unwrap_or(u64::MAX);
                    let next = acc
                        .batches
                        .keys()
                        .filter(|(dev, _)| *dev == device)
                        .map(|(_, s)| s + 1)
                        .max()
                        .unwrap_or(0);
                    if seq != next {
                        return reply(
                            req,
                            409,
                            json!({ "error": { "code": "seq_conflict" }, "expected": next }),
                        );
                    }
                    let sealed = body["sealed"].as_str().unwrap_or_default().to_string();
                    acc.batches.insert((device, seq), sealed);
                    reply(req, 201, json!({ "seq": seq }))
                }
                (Method::Post, ["batches", "read"]) => {
                    let cursor: BTreeMap<String, u64> =
                        serde_json::from_value(body["cursor"].clone()).unwrap_or_default();
                    let mut out = vec![];
                    for ((dev, seq), sealed) in &acc.batches {
                        if *seq >= cursor.get(dev).copied().unwrap_or(0) {
                            out.push(json!({ "device": dev, "seq": seq, "sealed": sealed }));
                        }
                        if out.len() == page {
                            break;
                        }
                    }
                    let more = out.len() == page;
                    reply(
                        req,
                        200,
                        json!({ "batches": out, "more": more, "generation": acc.generation }),
                    )
                }
                _ => err(req, 404, "not_found"),
            }
        }
        _ => err(req, 404, "not_found"),
    }
}
