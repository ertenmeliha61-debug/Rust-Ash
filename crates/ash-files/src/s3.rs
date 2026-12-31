//! S3, and what speaks its protocol.

use crate::storage::{About, Info, Link, Part, Storage, UploadLink, check_key};
use ash::types::file::File;
use ash::{AshError, Result};
use ash_remote::{Answer, Call, Remote, encode};
use hmac::{Hmac, Mac};
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use std::fmt::{self, Write};
use std::io::Read;
use std::time::Duration;

/// The most bytes that S3 takes or copies in one request.
const MAX_SIZE: u64 = 5 * 1024 * 1024 * 1024;
/// The most time that a link can work.
const MAX_TIME: u64 = 7 * 24 * 60 * 60;
const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Files in a bucket of S3, MinIO, R2 or another system with the same protocol.
///
/// ```no_run
/// use ash_files::S3;
///
/// let key = |name| std::env::var(name).unwrap_or_default();
/// let bucket = S3::new("shop-files", "ap-northeast-2", key("S3_KEY"), key("S3_SECRET"));
/// ash_files::set_storage(bucket);
///
/// let minio = S3::new("shop-files", "us-east-1", "minio", key("S3_SECRET"))
///     .endpoint("http://127.0.0.1:9000");
/// ```
///
/// The bucket should not be public: links are signed. One file has at most 5 GB, because it is sent in one request.
#[derive(Clone)]
pub struct S3 {
    bucket: String,
    region: String,
    access_key: String,
    secret_key: String,
    session_token: Option<String>,
    endpoint: Option<String>,
    /// Where clients find it.
    public_endpoint: Option<String>,
    virtual_host: bool,
    remote: Remote,
}
impl S3 {
    pub fn new(
        bucket: impl Into<String>,
        region: impl Into<String>,
        access_key: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> S3 {
        let s3 = S3 {
            bucket: bucket.into(),
            region: region.into(),
            access_key: access_key.into(),
            secret_key: secret_key.into(),
            session_token: None,
            endpoint: None,
            public_endpoint: None,
            // The certificate of Amazon is not valid for a bucket with a `.` in its name.
            virtual_host: true,
            remote: Remote::new("s3", ""),
        };
        let virtual_host = !s3.bucket.contains('.');
        S3 { virtual_host, ..s3 }.connect()
    }
    /// The address of another system than Amazon, such as `https://<account>.r2.cloudflarestorage.com`. The bucket is
    /// then a part of the path, see [`S3::virtual_host`].
    pub fn endpoint(self, address: &str) -> S3 {
        let endpoint = Some(address.trim_end_matches('/').to_owned());
        S3 { endpoint, virtual_host: false, ..self }.connect()
    }
    /// The address that clients use, when it is another one than the [`endpoint`](S3::endpoint) for this program. All
    /// links lead there.
    pub fn public_endpoint(mut self, address: &str) -> S3 {
        self.public_endpoint = Some(address.trim_end_matches('/').to_owned());
        self
    }
    /// Whether the bucket is a part of the host, `bucket.s3.eu-west-1.amazonaws.com`, or of the path.
    pub fn virtual_host(self, virtual_host: bool) -> S3 {
        S3 { virtual_host, ..self }.connect()
    }
    /// For keys that only work for some time.
    pub fn session_token(mut self, token: impl Into<String>) -> S3 {
        self.session_token = Some(token.into());
        self
    }

    fn connect(mut self) -> S3 {
        self.remote = Remote::new("s3", &self.base()).timeout(Duration::from_secs(30)).retries(2);
        self
    }
    /// The address of the bucket.
    fn base(&self) -> String {
        let amazon = || format!("https://s3.{}.amazonaws.com", self.region);
        self.bucket_at(&self.endpoint.clone().unwrap_or_else(amazon))
    }
    /// The same for clients.
    fn public_base(&self) -> String {
        self.public_endpoint.as_ref().map_or_else(|| self.base(), |address| self.bucket_at(address))
    }
    fn bucket_at(&self, endpoint: &str) -> String {
        match endpoint.split_once("://") {
            Some((scheme, host)) if self.virtual_host => {
                format!("{scheme}://{}.{host}", self.bucket)
            }
            _ => format!("{endpoint}/{}", self.bucket),
        }
    }

    /// Adds the signature to a call. `more` are headers that are signed as well.
    fn sign<'a>(
        &self,
        mut call: Call<'a>,
        method: &str,
        key: &str,
        hash: &str,
        more: &[(&str, &str)],
    ) -> Call<'a> {
        let (host, path) = place(&self.base(), key);
        let now = time_text(Timestamp::now());
        let mut headers = vec![
            ("host", host.as_str()),
            ("x-amz-content-sha256", hash),
            ("x-amz-date", now.as_str()),
        ];
        headers.extend(self.session_token.as_deref().map(|token| ("x-amz-security-token", token)));
        headers.extend(more);
        headers.sort();
        let request = Request { method, path: &path, query: "", headers: &headers, hash };
        let (scope, names) = (self.scope(&now), request.header_names());
        let signature = self.signature(&request, &now);
        for (name, value) in headers.iter().filter(|(name, _)| *name != "host") {
            call = call.header(name, value);
        }
        // Some systems do not say how large a file is when they could compress it.
        call = call.header("accept-encoding", "identity");
        let key = &self.access_key;
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={key}/{scope},SignedHeaders={names},Signature={signature}"
        );
        call.header("authorization", &authorization)
    }
    /// An address that has its signature in the query.
    fn signed_link(
        &self,
        method: &str,
        key: &str,
        now: &str,
        time: Duration,
        headers: &[(&str, &str)],
        query: &[(&str, &str)],
    ) -> String {
        let base = self.public_base();
        let (host, path) = place(&base, key);
        let mut signed = vec![("host", host.as_str())];
        signed.extend(headers);
        signed.sort();
        let request =
            Request { method, path: &path, query: "", headers: &signed, hash: "UNSIGNED-PAYLOAD" };
        let credential = format!("{}/{}", self.access_key, self.scope(now));
        let (names, seconds) = (request.header_names(), time.as_secs().clamp(1, MAX_TIME));
        let seconds = seconds.to_string();
        let mut pairs = vec![
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256"),
            ("X-Amz-Credential", &credential),
            ("X-Amz-Date", now),
            ("X-Amz-Expires", &seconds),
            ("X-Amz-SignedHeaders", &names),
        ];
        pairs.extend(self.session_token.as_deref().map(|token| ("X-Amz-Security-Token", token)));
        pairs.extend(query);
        pairs.sort();
        let pairs = pairs.iter().map(|(name, value)| format!("{}={}", encode(name), encode(value)));
        let query = pairs.collect::<Vec<_>>().join("&");
        let signature = self.signature(&Request { query: &query, ..request }, now);
        let scheme = base.split_once("://").map_or("https", |(scheme, _)| scheme);
        format!("{scheme}://{host}{path}?{query}&X-Amz-Signature={signature}")
    }

    fn scope(&self, now: &str) -> String {
        format!("{}/{}/s3/aws4_request", &now[..8], self.region)
    }
    fn signature(&self, request: &Request<'_>, now: &str) -> String {
        let scope = self.scope(now);
        let hash = hex(&Sha256::digest(request.text()));
        let mut key = hmac(format!("AWS4{}", self.secret_key).as_bytes(), &now[..8]);
        for part in [&self.region, "s3", "aws4_request"] {
            key = hmac(&key, part);
        }
        hex(&hmac(&key, &format!("AWS4-HMAC-SHA256\n{now}\n{scope}\n{hash}")))
    }
}
/// The host, and the path of a file in it.
fn place(base: &str, key: &str) -> (String, String) {
    let rest = base.split_once("://").map_or(base, |(_, rest)| rest);
    let (host, folder) = rest.split_once('/').unwrap_or((rest, ""));
    let folder = if folder.is_empty() { String::new() } else { format!("/{folder}") };
    // The usual port is not sent as a part of the host.
    let port = if base.starts_with("https") { ":443" } else { ":80" };
    let host = host.strip_suffix(port).unwrap_or(host).to_owned();
    (host, format!("{folder}/{}", encode_path(key)))
}
/// A request in the form that is signed.
struct Request<'a> {
    method: &'a str,
    path: &'a str,
    query: &'a str,
    /// In small letters, sorted by name.
    headers: &'a [(&'a str, &'a str)],
    hash: &'a str,
}
impl Request<'_> {
    fn header_names(&self) -> String {
        self.headers.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(";")
    }
    fn text(&self) -> String {
        let headers = self.headers.iter().map(|(name, value)| format!("{name}:{value}\n"));
        let (headers, names) = (headers.collect::<String>(), self.header_names());
        let Request { method, path, query, hash, .. } = self;
        format!("{method}\n{path}\n{query}\n{headers}\n{names}\n{hash}")
    }
}
fn hmac(key: &[u8], text: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("a key can have any length");
    mac.update(text.as_bytes());
    mac.finalize().into_bytes().to_vec()
}
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        _ = write!(text, "{byte:02x}");
        text
    })
}
fn encode_path(key: &str) -> String {
    key.split('/').map(encode).collect::<Vec<_>>().join("/")
}
/// `20130524T000000Z`
fn time_text(time: Timestamp) -> String {
    time.strftime("%Y%m%dT%H%M%SZ").to_string()
}

/// `None` for a file that does not exist. Says why S3 has refused something, which it only does in the content.
fn answered<T>(result: Result<T>) -> Result<Option<T>> {
    let error = match result {
        Ok(answer) => return Ok(Some(answer)),
        Err(error) => error,
    };
    match Answer::of(&error) {
        Some(answer) if answer.status() == 404 && problem(answer) != Some("NoSuchBucket") => {
            Ok(None)
        }
        Some(answer) if answer.status() < 500 => Err(AshError::unavailable(format!(
            "S3 has refused a call with the status {}: {}. Look at the keys, the region and the permissions",
            answer.status(),
            problem(answer).unwrap_or("it says nothing more"),
        ))),
        _ => Err(error),
    }
}
/// `SignatureDoesNotMatch`
fn problem(answer: &Answer) -> Option<&str> {
    let code = answer.text().ok()?.split_once("<Code>")?.1.split_once("</Code>")?.0;
    code.bytes().all(|byte| byte.is_ascii_alphanumeric()).then_some(code)
}
fn missing() -> AshError {
    AshError::unavailable("S3 does not have the bucket or the file")
}

impl Storage for S3 {
    fn put(&self, key: &str, file: &File, about: &About) -> Result<()> {
        check_key(key)?;
        if about.size > MAX_SIZE {
            return Err(AshError::framework("a file in S3 can have at most 5 GB"));
        }
        // A slow line still has the time that it needs.
        let time = Duration::from_secs(60 + about.size / 250_000);
        let call = self.remote.put(&encode_path(key)).timeout(time);
        let call = self.sign(call, "PUT", key, &about.sha256, &[]);
        let sent = call.stream(&about.content_type, about.size, || file.open()).send();
        answered(sent)?.ok_or_else(missing).map(|_| ())
    }
    fn open(&self, key: &str, part: Option<Part>) -> Result<Option<Box<dyn Read + Send>>> {
        check_key(key)?;
        let range = part.map(|part| format!("bytes={}-{}", part.first, part.last));
        let more: Vec<_> = range.iter().map(|range| ("range", range.as_str())).collect();
        let call = self.sign(self.remote.get(&encode_path(key)), "GET", key, EMPTY, &more);
        Ok(answered(call.open())?.map(|download| Box::new(download) as Box<dyn Read + Send>))
    }
    fn info(&self, key: &str) -> Result<Option<Info>> {
        check_key(key)?;
        let call = self.sign(self.remote.head(&encode_path(key)), "HEAD", key, EMPTY, &[]);
        let Some(answer) = answered(call.send())? else { return Ok(None) };
        let size = answer.header("content-length").and_then(|size| size.parse().ok());
        let size = size.ok_or_else(|| AshError::unavailable("S3 did not say how large a file is"));
        Ok(Some(Info { size: size? }))
    }
    fn copy(&self, from: &str, to: &str, content_type: &str) -> Result<()> {
        check_key(from)?;
        check_key(to)?;
        let source = format!("/{}/{}", encode(&self.bucket), encode_path(from));
        let more = [
            ("content-type", content_type),
            ("x-amz-copy-source", source.as_str()),
            ("x-amz-metadata-directive", "REPLACE"),
        ];
        let call = self.remote.put(&encode_path(to)).timeout(Duration::from_secs(300));
        // Without a content there would be no `Content-Length`, which S3 needs.
        let call = call.bytes(content_type, vec![]);
        let answer = answered(self.sign(call, "PUT", to, EMPTY, &more).send())?;
        // It begins to answer before it has finished, so the status is no proof.
        match answer.ok_or_else(missing)? {
            answer if answer.text().is_ok_and(|text| text.contains("<Error>")) => {
                let problem = problem(&answer).unwrap_or_default();
                Err(AshError::unavailable(format!("S3 could not copy a file: {problem}")))
            }
            _ => Ok(()),
        }
    }
    fn remove(&self, key: &str) -> Result<()> {
        check_key(key)?;
        let call = self.sign(self.remote.delete(&encode_path(key)), "DELETE", key, EMPTY, &[]);
        answered(call.send()).map(|_| ())
    }
    fn link(&self, key: &str, link: &Link) -> Result<Option<String>> {
        check_key(key)?;
        let query = [
            ("response-content-disposition", link.disposition.as_str()),
            ("response-content-type", link.content_type.as_str()),
        ];
        let now = time_text(Timestamp::now());
        Ok(Some(self.signed_link("GET", key, &now, link.time, &[], &query)))
    }
    fn upload_link(
        &self,
        key: &str,
        time: Duration,
        size: u64,
        content_type: &str,
    ) -> Result<Option<UploadLink>> {
        check_key(key)?;
        let length = size.to_string();
        let headers = [("content-length", length.as_str()), ("content-type", content_type)];
        let now = time_text(Timestamp::now());
        let url = self.signed_link("PUT", key, &now, time, &headers, &[]);
        let headers = vec![("content-type", content_type.to_owned())];
        Ok(Some(UploadLink { method: "PUT", url, headers }))
    }
    /// Needs the permission `s3:ListBucket`.
    fn check(&self) -> Result<()> {
        let call = self.sign(self.remote.head("/"), "HEAD", "", EMPTY, &[]);
        answered(call.send())?.ok_or_else(missing).map(|_| ())
    }
}
/// Without the keys.
impl fmt::Debug for S3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "S3({:?} in {:?})", self.bucket, self.region)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The account of the documentation of AWS.
    fn example() -> S3 {
        let secret = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
        S3::new("examplebucket", "us-east-1", "AKIAIOSFODNN7EXAMPLE", secret)
    }

    #[test]
    fn signature_of_the_documentation() {
        let headers = [
            ("host", "examplebucket.s3.amazonaws.com"),
            ("range", "bytes=0-9"),
            ("x-amz-content-sha256", EMPTY),
            ("x-amz-date", "20130524T000000Z"),
        ];
        let request =
            Request { method: "GET", path: "/test.txt", query: "", headers: &headers, hash: EMPTY };
        assert_eq!(
            example().signature(&request, "20130524T000000Z"),
            "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }
    #[test]
    fn link_of_the_documentation() {
        // The example has a host without the region.
        let s3 = example().endpoint("https://s3.amazonaws.com").virtual_host(true);
        let day = Duration::from_secs(86400);
        let link = s3.signed_link("GET", "test.txt", "20130524T000000Z", day, &[], &[]);
        assert_eq!(
            link,
            "https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256\
             &X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request\
             &X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host\
             &X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        );
    }
    #[test]
    fn addresses() {
        let host = place(&example().base(), "a/b.png").0;
        assert_eq!(host, "examplebucket.s3.us-east-1.amazonaws.com");
        let minio = example().endpoint("http://minio:9000/");
        let expected = ("minio:9000".to_owned(), "/examplebucket/a/b.png".to_owned());
        assert_eq!(place(&minio.base(), "a/b.png"), expected);
        let minio = minio.public_endpoint("https://files.example");
        let link = minio.signed_link("GET", "a", "20130524T000000Z", Duration::ZERO, &[], &[]);
        assert!(link.starts_with("https://files.example/examplebucket/a?X-Amz-"));
        assert!(!format!("{minio:?}").contains("wJalr"));
    }
}
