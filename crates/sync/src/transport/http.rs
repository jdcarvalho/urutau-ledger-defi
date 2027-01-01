//! Transport to the Urutau Sync service: an anonymous account (16-digit number) keeps the key file
//! and, per device, the sealed batches. Requests carry the auth key derived from the master key;
//! the service keeps only its hash and never sees the data key.
//!
//! Blocking: call it off the async runtime (e.g. `spawn_blocking`).

use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{account_scope, Cursor, Envelope, Reading, Transport};
use crate::crypto::KeyFile;
use crate::link::NewReader;
use crate::{SyncError, SyncResult};

/// An account number: 16 digits, no leading zero.
pub fn valid_account_number(n: &str) -> bool {
    n.len() == 16 && n.bytes().all(|b| b.is_ascii_digit()) && !n.starts_with('0')
}

/// A new random account number.
pub fn new_account_number() -> SyncResult<String> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).map_err(|e| SyncError::Invalid(format!("random: {e}")))?;
    // 250 is a multiple of 10: no modulo bias after rejecting 250..=255.
    let mut digits = String::with_capacity(16);
    let mut pool = b.to_vec();
    while digits.len() < 16 {
        let Some(x) = pool.pop() else {
            let mut more = [0u8; 16];
            getrandom::getrandom(&mut more)
                .map_err(|e| SyncError::Invalid(format!("random: {e}")))?;
            pool.extend_from_slice(&more);
            continue;
        };
        if x >= 250 {
            continue;
        }
        let d = x % 10;
        if digits.is_empty() && d == 0 {
            continue;
        }
        digits.push(char::from(b'0' + d));
    }
    Ok(digits)
}

/// What the service says about an account.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub number: String,
    pub paid_until: Option<String>,
    pub active: bool,
    pub storage_bytes: u64,
    pub quota_bytes: u64,
}

/// A device that only reads, linked to the account.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reader {
    pub id: String,
    pub platform: Option<String>,
    pub linked_at: String,
    pub last_seen_at: Option<String>,
}

/// A code waiting to be used.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderLink {
    pub id: String,
    /// Seconds.
    pub expires_in: u32,
}

pub struct HttpTransport {
    base: String,
    account: String,
    auth: Option<String>,
    client: Client,
}

#[derive(Deserialize)]
struct Page {
    batches: Vec<Wire>,
    more: bool,
    #[serde(default)]
    generation: u64,
}

#[derive(Deserialize)]
struct Wire {
    device: String,
    seq: u64,
    sealed: String,
}

impl HttpTransport {
    pub fn new(base: &str, account: &str) -> SyncResult<Self> {
        if !valid_account_number(account) {
            return Err(SyncError::Invalid("account number".into()));
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent("Urutau")
            .build()
            .map_err(|e| SyncError::Network(e.to_string()))?;
        Ok(HttpTransport {
            base: base.trim_end_matches('/').to_string(),
            account: account.to_string(),
            auth: None,
            client,
        })
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    fn url(&self, path: &str) -> String {
        format!("{}/v1/accounts{}", self.base, path)
    }

    fn authed(&self, rb: RequestBuilder) -> SyncResult<RequestBuilder> {
        let token = self.auth.as_ref().ok_or(SyncError::Unauthorized)?;
        Ok(rb.header("authorization", format!("Urutau {token}")))
    }

    fn send(rb: RequestBuilder) -> SyncResult<Response> {
        let res = rb.send().map_err(|e| SyncError::Network(e.to_string()))?;
        match res.status() {
            s if s.is_success() => Ok(res),
            StatusCode::UNAUTHORIZED => Err(SyncError::Unauthorized),
            StatusCode::PAYMENT_REQUIRED => Err(SyncError::Inactive),
            StatusCode::NOT_FOUND => Err(SyncError::NotFound),
            s => Err(SyncError::Server(
                s.as_u16(),
                res.text().unwrap_or_default(),
            )),
        }
    }

    fn json<T: for<'de> Deserialize<'de>>(res: Response) -> SyncResult<T> {
        res.json().map_err(|e| SyncError::Network(e.to_string()))
    }

    /// Validity and usage of the account (needs the auth key).
    pub fn status(&self) -> SyncResult<AccountStatus> {
        let rb = self.authed(self.client.get(self.url(&format!("/{}", self.account))))?;
        Self::json(Self::send(rb)?)
    }

    /// Erases the account and everything in it from the service, for every device.
    pub fn delete_account(&self) -> SyncResult<()> {
        let rb = self.authed(self.client.delete(self.url(&format!("/{}", self.account))))?;
        Self::send(rb).map(|_| ())
    }

    /// Whether the web app is open to the public. A service from before it says no.
    pub fn web_app_available(&self) -> SyncResult<bool> {
        #[derive(Deserialize)]
        struct Body {
            available: bool,
        }
        match Self::send(self.client.get(format!("{}/v1/web-app", self.base))) {
            Ok(res) => Ok(Self::json::<Body>(res)?.available),
            Err(SyncError::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn create_reader(&self, r: &NewReader) -> SyncResult<ReaderLink> {
        let url = self.url(&format!("/{}/readers", self.account));
        let rb = self.authed(self.client.post(url).json(r))?;
        Self::json(Self::send(rb)?)
    }

    pub fn readers(&self) -> SyncResult<Vec<Reader>> {
        #[derive(Deserialize)]
        struct Body {
            readers: Vec<Reader>,
        }
        let url = self.url(&format!("/{}/readers", self.account));
        let rb = self.authed(self.client.get(url))?;
        Ok(Self::json::<Body>(Self::send(rb)?)?.readers)
    }

    /// Removes a linked device, or cancels a code not used yet.
    pub fn delete_reader(&self, id: &str) -> SyncResult<()> {
        if !super::valid_device_id(id) {
            return Err(SyncError::Invalid("reader id".into()));
        }
        let url = self.url(&format!("/{}/readers/{id}", self.account));
        let rb = self.authed(self.client.delete(url))?;
        Self::send(rb).map(|_| ())
    }
}

fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Transport for HttpTransport {
    /// Batches are bound to the account: one can't be replayed into another account.
    fn scope(&self) -> String {
        account_scope(&self.account)
    }

    fn key_file(&self) -> SyncResult<Option<KeyFile>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            key_file: KeyFile,
        }
        match Self::send(
            self.client
                .get(self.url(&format!("/{}/keyfile", self.account))),
        ) {
            Ok(res) => Ok(Some(Self::json::<Body>(res)?.key_file)),
            Err(SyncError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Creates the account with its key file; the account number must be free.
    fn put_key_file(&mut self, kf: &KeyFile) -> SyncResult<()> {
        let token = self.auth.as_ref().ok_or(SyncError::Unauthorized)?;
        let body = json!({ "number": self.account, "authHash": sha256_hex(token), "keyFile": kf });
        match Self::send(
            self.client
                .post(format!("{}/v1/accounts", self.base))
                .json(&body),
        ) {
            Ok(_) => Ok(()),
            Err(SyncError::Server(409, _)) => Err(SyncError::Exists),
            Err(e) => Err(e),
        }
    }

    fn next_seq(&self, device: &str) -> SyncResult<u64> {
        #[derive(Deserialize)]
        struct Body {
            seq: u64,
        }
        let rb = self.authed(
            self.client
                .get(self.url(&format!("/{}/devices/{device}/next", self.account))),
        )?;
        Ok(Self::json::<Body>(Self::send(rb)?)?.seq)
    }

    fn append(&mut self, env: &Envelope) -> SyncResult<()> {
        let body =
            json!({ "device": env.device, "seq": env.seq, "sealed": B64.encode(&env.sealed) });
        let rb = self.authed(
            self.client
                .post(self.url(&format!("/{}/batches", self.account)))
                .json(&body),
        )?;
        Self::send(rb).map(|_| ())
    }

    fn read_since(&self, cursor: &Cursor) -> SyncResult<Reading> {
        let mut at = cursor.clone();
        let mut out = Vec::new();
        loop {
            let rb = self.authed(
                self.client
                    .post(self.url(&format!("/{}/batches/read", self.account)))
                    .json(&json!({ "cursor": at })),
            )?;
            let page: Page = Self::json(Self::send(rb)?)?;
            let got = page.batches.len();
            for w in page.batches {
                let sealed = B64
                    .decode(w.sealed)
                    .map_err(|e| SyncError::Invalid(format!("batch encoding: {e}")))?;
                at.insert(w.device.clone(), w.seq + 1);
                out.push(Envelope {
                    device: w.device,
                    seq: w.seq,
                    sealed,
                });
            }
            if !page.more || got == 0 {
                return Ok(Reading {
                    batches: out,
                    generation: page.generation,
                });
            }
        }
    }

    fn authenticate(&mut self, auth_token: &str) {
        self.auth = Some(auth_token.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::KdfParams;
    use crate::transport::test_server::TestServer;
    use crate::{Clock, Entity, Op, Session};
    use serde_json::json;

    const PHRASE: &str = "URUTAU-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMVJ";

    #[test]
    fn account_numbers_are_16_digits_without_a_leading_zero() {
        for _ in 0..200 {
            let n = new_account_number().unwrap();
            assert!(valid_account_number(&n), "{n}");
        }
        assert!(!valid_account_number("0123456789012345"));
        assert!(!valid_account_number("123456789012345"));
        assert!(!valid_account_number("12345678901234a6"));
    }

    #[test]
    fn two_devices_sync_through_the_service() {
        let server = TestServer::start();
        let number = new_account_number().unwrap();
        let mut mac = Session::create(
            HttpTransport::new(&server.url, &number).unwrap(),
            "mac",
            PHRASE,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        // The number is taken now.
        assert!(matches!(
            Session::create(
                HttpTransport::new(&server.url, &number).unwrap(),
                "pc",
                PHRASE,
                KdfParams::insecure_for_tests()
            ),
            Err(SyncError::Exists)
        ));
        let mut clock = Clock::new("mac", None).unwrap();
        for i in 0..3 {
            let hlc = clock.tick(i);
            mac.push(vec![Op::put(
                Entity::Wallet,
                format!("carteira-secreta-{i}"),
                hlc,
                json!(i),
            )])
            .unwrap();
        }
        // The service never sees the content.
        assert!(!server.dump().contains("carteira-secreta"));

        let pc = Session::join(
            HttpTransport::new(&server.url, &number).unwrap(),
            "pc",
            &PHRASE.to_lowercase(),
        )
        .unwrap();
        let mut cursor = Cursor::new();
        let ops = pc.pull(&mut cursor).unwrap().ops;
        assert_eq!(ops.len(), 3);
        assert_eq!(cursor.get("mac"), Some(&3));
        assert!(pc.pull(&mut cursor).unwrap().ops.is_empty());
    }

    #[test]
    fn service_answers_become_typed_errors() {
        let server = TestServer::start();
        let number = new_account_number().unwrap();
        // No such account to join.
        assert!(matches!(
            Session::join(
                HttpTransport::new(&server.url, &number).unwrap(),
                "pc",
                PHRASE
            ),
            Err(SyncError::NotFound)
        ));
        let mut mac = Session::create(
            HttpTransport::new(&server.url, &number).unwrap(),
            "mac",
            PHRASE,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        // Unpaid: nothing goes in or out.
        server.set_active(&number, false);
        let hlc = Clock::new("mac", None).unwrap().tick(1);
        assert!(matches!(
            mac.push(vec![Op::put(Entity::Wallet, "w", hlc, json!(1))]),
            Err(SyncError::Inactive)
        ));
        // A wrong key can't read.
        let mut other = HttpTransport::new(&server.url, &number).unwrap();
        other.authenticate("chave-errada");
        assert!(matches!(other.status(), Err(SyncError::Unauthorized)));
        // Nobody listening.
        let gone = HttpTransport::new("http://127.0.0.1:9", &number).unwrap();
        assert!(matches!(gone.key_file(), Err(SyncError::Network(_))));
    }

    /// Against a real service: `URUTAU_SYNC_API=https://api.urutau.xyz cargo test -p portfolio-sync
    /// --features http live -- --ignored --nocapture`. Leaves an unpaid account behind; the printed
    /// number can be deleted from D1.
    #[test]
    #[ignore]
    fn live_service_creates_joins_and_refuses_unpaid() {
        let base = std::env::var("URUTAU_SYNC_API").expect("URUTAU_SYNC_API");
        let number = new_account_number().unwrap();
        println!("account {number}");
        let mut mac = Session::create(
            HttpTransport::new(&base, &number).unwrap(),
            "d-live00000001",
            PHRASE,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let pc = Session::join(
            HttpTransport::new(&base, &number).unwrap(),
            "d-live00000002",
            PHRASE,
        )
        .unwrap();
        let mut t = HttpTransport::new(&base, &number).unwrap();
        t.authenticate(&crate::crypto::Keys::derive(pc.master()).auth_token());
        let st = t.status().unwrap();
        assert!(!st.active);
        let hlc = Clock::new("d-live00000001", None).unwrap().tick(1);
        assert!(matches!(
            mac.push(vec![Op::put(Entity::Wallet, "w", hlc, json!(1))]),
            Err(SyncError::Inactive)
        ));
        assert!(matches!(
            Session::join(
                HttpTransport::new(&base, &number).unwrap(),
                "d-live00000003",
                &crate::recovery::generate().unwrap()
            ),
            Err(SyncError::WrongPassphrase)
        ));
    }

    /// The whole linking against the real API, where every account counts as paid:
    /// `npx wrangler dev --var ALL_ACTIVE:1` in urutau-sync/api, then
    /// `URUTAU_SYNC_API=http://localhost:8787 cargo test -p portfolio-sync --features http -- --ignored local_service`.
    #[test]
    #[ignore]
    fn local_service_links_a_phone_that_only_reads() {
        let base = std::env::var("URUTAU_SYNC_API").expect("URUTAU_SYNC_API");
        let number = new_account_number().unwrap();
        let new = || HttpTransport::new(&base, &number).unwrap();
        let kdf = KdfParams::insecure_for_tests();
        let mut mac = Session::create(new(), "d-live00000001", PHRASE, kdf).unwrap();
        let hlc = Clock::new("d-live00000001", None).unwrap().tick(1);
        mac.push(vec![Op::put(Entity::Wallet, "w", hlc, json!({"n": 1}))])
            .unwrap();
        let mut owner = new();
        owner.authenticate(&mac.keys().auth_token());
        owner.web_app_available().unwrap();

        let (code, reader) = crate::link::create(&number, mac.keys()).unwrap();
        let made = owner.create_reader(&reader).unwrap();
        assert!(made.expires_in > 0 && owner.readers().unwrap().is_empty());
        let claim = || {
            let id = crate::link::link_id(&code).unwrap();
            owner
                .client
                .post(format!("{base}/v1/links/claim"))
                .json(&json!({"linkId": id, "platform": "android"}))
                .send()
                .unwrap()
        };
        let got: serde_json::Value = claim().json().unwrap();
        assert_eq!(claim().status(), StatusCode::NOT_FOUND);
        let phone = crate::link::accept(&code, got["sealed"].as_str().unwrap()).unwrap();

        let as_phone = |rb: RequestBuilder| {
            rb.header("authorization", format!("Urutau-Read {}", phone.access))
                .send()
                .unwrap()
        };
        let read = || {
            let url = owner.url(&format!("/{}/batches/read", phone.account));
            as_phone(owner.client.post(url).json(&json!({"cursor": {}})))
        };
        let page: Page = read().json().unwrap();
        let w = &page.batches[0];
        let sealed = B64.decode(&w.sealed).unwrap();
        let scope = account_scope(&phone.account);
        let batch =
            crate::batch::open_batch_with(&phone.data_key, &scope, &w.device, w.seq, &sealed)
                .unwrap();
        assert_eq!(batch.ops[0].id, "w");
        let delete = as_phone(owner.client.delete(owner.url(&format!("/{number}"))));
        assert_eq!(delete.status(), StatusCode::UNAUTHORIZED);

        let list = owner.readers().unwrap();
        assert_eq!(list[0].platform.as_deref(), Some("android"));
        assert_eq!(list[0].id, made.id);
        owner.delete_reader(&made.id).unwrap();
        assert_eq!(read().status(), StatusCode::UNAUTHORIZED);
        owner.delete_account().unwrap();
    }

    #[test]
    fn long_logs_are_read_in_pages() {
        let server = TestServer::start();
        server.set_page(2);
        let number = new_account_number().unwrap();
        let mut mac = Session::create(
            HttpTransport::new(&server.url, &number).unwrap(),
            "mac",
            PHRASE,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let mut clock = Clock::new("mac", None).unwrap();
        for i in 0..5 {
            let hlc = clock.tick(i);
            mac.push(vec![Op::put(Entity::Wallet, "w", hlc, json!(i))])
                .unwrap();
        }
        let pc = Session::join(
            HttpTransport::new(&server.url, &number).unwrap(),
            "pc",
            PHRASE,
        )
        .unwrap();
        let mut cursor = Cursor::new();
        assert_eq!(pc.pull(&mut cursor).unwrap().ops.len(), 5);
        assert_eq!(cursor.get("mac"), Some(&5));
    }
}
