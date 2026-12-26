//! A narrow Sigstore bundle verifier: the part of a Sigstore client the
//! updater needs to trust a build provenance attestation (ASDLC-BAJR).
//!
//! [`verify`] takes a Sigstore bundle (`application/vnd.dev.sigstore.bundle`,
//! v0.1 to v0.3, as GitHub's attestations API serves it) whose content is a
//! DSSE envelope, and checks, against a pinned [`Trust`]:
//!
//! 1. the signing certificate chains to the pinned Fulcio intermediate and
//!    root, each certificate valid at the time the transparency log
//!    integrated the entry;
//! 2. the envelope's one signature is the DSSE pre-authentication encoding
//!    of its payload type and payload, signed by the certificate's key;
//! 3. the bundle's transparency-log entry carries an inclusion promise
//!    (signed entry timestamp) signed by the pinned Rekor key, for a `dsse`
//!    entry whose payload hash, signature and verifier are this envelope's
//!    and this certificate.
//!
//! It returns the payload and the certificate's Fulcio identity; whoever
//! calls it decides which identity it accepts. It does not verify the
//! entry's Merkle inclusion proof nor its checkpoint (the inclusion promise
//! stands for them, as in Sigstore's own clients when it is present), nor a
//! signed timestamp: a bundle with no inclusion promise is refused, so one
//! from a log that gives none (Rekor v2) is refused until this verifier
//! learns it.
//!
//! The pinned trust is Sigstore's public-good instance ([`Trust::public_good`]):
//! the files in `src/sigstore/`, copied from Sigstore's TUF repository
//! (`trusted_root.json`). They change rarely; when Sigstore rotates its
//! Fulcio intermediate or its Rekor key, a release that carries the new
//! files is the update, published before the old ones stop signing
//! (`docs/setup/bridge.md`, "The binary").
use base64::Engine;
use ring::signature::{self, UnparsedPublicKey, VerificationAlgorithm};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// What a [`verify`] trusts: the Fulcio certificate chain that issues the
/// signing certificates, from its intermediate to its root, and the
/// transparency log's public key.
pub struct Trust {
    chain: Vec<Cert>,
    rekor: PublicKey,
    rekor_id: [u8; 32],
}

impl Trust {
    /// Sigstore's public-good instance: the Fulcio root `sigstore` and its
    /// intermediate `sigstore-intermediate` (valid until 2031-10-05), and
    /// the Rekor log `rekor.sigstore.dev`.
    pub fn public_good() -> Trust {
        Trust::new(
            &[
                pem(include_str!("sigstore/fulcio-intermediate.pem")),
                pem(include_str!("sigstore/fulcio-root.pem")),
            ],
            &pem(include_str!("sigstore/rekor.pem")),
        )
        .expect("the pinned Sigstore trust root parses")
    }

    /// A trust of the certificates `chain` (DER, the intermediate first,
    /// each signed by the next, the root last) and the log key `rekor` (a
    /// DER SubjectPublicKeyInfo).
    pub fn new(chain: &[Vec<u8>], rekor: &[u8]) -> Result<Trust, String> {
        let chain = chain
            .iter()
            .map(|der| Cert::parse(der))
            .collect::<Result<Vec<_>, _>>()?;
        if chain.is_empty() {
            return Err("an empty certificate chain".into());
        }
        Ok(Trust {
            chain,
            rekor: PublicKey::from_spki(rekor)?,
            rekor_id: Sha256::digest(rekor).into(),
        })
    }
}

/// The DER bytes of a PEM block's base64 body.
fn pem(text: &str) -> Vec<u8> {
    let body: String = text.lines().filter(|l| !l.starts_with("-----")).collect();
    b64(&body).expect("the pinned PEM is base64")
}

fn b64(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|e| e.to_string())
}

/// The identity Fulcio wrote in a signing certificate issued to a GitHub
/// Actions workflow: its subject alternative name and the extensions of
/// OID arc 1.3.6.1.4.1.57264.1 that name the workflow run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Identity {
    /// The subject alternative name, a URI: the workflow file that signed
    /// (`https://github.com/<owner>/<repo>/<path>@<ref>`).
    pub san: String,
    /// The OIDC issuer (`…57264.1.8`).
    pub issuer: Option<String>,
    /// The runner environment, `github-hosted` or `self-hosted` (`…1.11`).
    pub runner_environment: Option<String>,
    /// The repository the run built (`…1.12`).
    pub source_repository: Option<String>,
    /// The commit the run built (`…1.13`).
    pub source_digest: Option<String>,
    /// The ref the run built (`…1.14`).
    pub source_ref: Option<String>,
}

/// A bundle [`verify`] accepted.
#[derive(Debug)]
pub struct Verified {
    /// The DSSE envelope's payload type.
    pub payload_type: String,
    /// The payload the signature covers.
    pub payload: Vec<u8>,
    /// Who signed it.
    pub identity: Identity,
    /// When the transparency log integrated it (Unix seconds).
    pub integrated_time: i64,
}

/// Verify `bundle` against `trust` (module documentation). Any part
/// missing, malformed or not matching refuses the whole bundle.
pub fn verify(bundle: &Value, trust: &Trust) -> Result<Verified, String> {
    let media = bundle["mediaType"].as_str().unwrap_or_default();
    if !media.starts_with("application/vnd.dev.sigstore.bundle") {
        return Err("not a Sigstore bundle".into());
    }
    let material = &bundle["verificationMaterial"];
    // v0.3 carries the leaf alone; v0.1 and v0.2 a chain, the leaf first.
    let leaf = material["certificate"]["rawBytes"]
        .as_str()
        .or_else(|| material["x509CertificateChain"]["certificates"][0]["rawBytes"].as_str())
        .ok_or("no signing certificate")?;
    let leaf_der = b64(leaf).map_err(|e| format!("signing certificate: {e}"))?;
    let leaf = Cert::parse(&leaf_der).map_err(|e| format!("signing certificate: {e}"))?;

    let envelope = &bundle["dsseEnvelope"];
    let payload_type = envelope["payloadType"].as_str().ok_or("no DSSE envelope")?;
    let payload = b64(envelope["payload"].as_str().unwrap_or_default())
        .map_err(|e| format!("payload: {e}"))?;
    let signature = match envelope["signatures"].as_array().map(Vec::as_slice) {
        Some([one]) => {
            b64(one["sig"].as_str().unwrap_or_default()).map_err(|e| format!("signature: {e}"))?
        }
        _ => return Err("the envelope does not carry exactly one signature".into()),
    };
    if signature.is_empty() {
        return Err("an empty signature".into());
    }

    let integrated_time = logged(material, trust, &payload, &signature, &leaf_der)?;
    chained(&leaf, &trust.chain, integrated_time)?;
    leaf.key
        .verify(&pae(payload_type, &payload), &signature)
        .map_err(|()| "the DSSE signature is not the signing certificate's".to_string())?;
    Ok(Verified {
        payload_type: payload_type.to_string(),
        payload,
        identity: leaf.identity()?,
        integrated_time,
    })
}

/// The DSSE pre-authentication encoding of a payload: what its signature
/// covers.
fn pae(payload_type: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "DSSEv1 {} {payload_type} {} ",
        payload_type.len(),
        payload.len()
    )
    .into_bytes();
    out.extend_from_slice(payload);
    out
}

/// Check the bundle's one transparency-log entry: the pinned log signed its
/// inclusion promise, and the entry is the `dsse` record of this payload,
/// signature and certificate. Returns its integrated time.
fn logged(
    material: &Value,
    trust: &Trust,
    payload: &[u8],
    signature: &[u8],
    leaf: &[u8],
) -> Result<i64, String> {
    let entry = match material["tlogEntries"].as_array().map(Vec::as_slice) {
        Some([entry, ..]) => entry,
        _ => return Err("no transparency-log entry".into()),
    };
    let log_id = b64(entry["logId"]["keyId"].as_str().unwrap_or_default())
        .map_err(|e| format!("log id: {e}"))?;
    if log_id != trust.rekor_id {
        return Err("its transparency-log entry is not from the pinned log".into());
    }
    let number = |v: &Value| -> Option<i64> {
        v.as_str()
            .and_then(|s| s.parse().ok())
            .or_else(|| v.as_i64())
    };
    let integrated_time =
        number(&entry["integratedTime"]).ok_or("no integrated time in the log entry")?;
    let log_index = number(&entry["logIndex"]).ok_or("no index in the log entry")?;
    let body = entry["canonicalizedBody"]
        .as_str()
        .ok_or("no body in the log entry")?;
    let promise = b64(entry["inclusionPromise"]["signedEntryTimestamp"]
        .as_str()
        .ok_or("no inclusion promise in the log entry")?)
    .map_err(|e| format!("inclusion promise: {e}"))?;
    // Rekor signs the canonical JSON of these four fields, keys sorted.
    let signed = serde_json::json!({
        "body": body,
        "integratedTime": integrated_time,
        "logID": hex(&log_id),
        "logIndex": log_index,
    });
    trust
        .rekor
        .verify(signed.to_string().as_bytes(), &promise)
        .map_err(|()| "the log's inclusion promise is not the pinned log's".to_string())?;

    // The entry the log promised must be this envelope's.
    let record: Value = serde_json::from_slice(&b64(body)?).map_err(|e| e.to_string())?;
    if record["kind"].as_str() != Some("dsse") || record["apiVersion"].as_str() != Some("0.0.1") {
        return Err("its log entry is not a dsse 0.0.1 record".into());
    }
    let spec = &record["spec"];
    let payload_hash = format!("{:x}", Sha256::digest(payload));
    if spec["payloadHash"]["algorithm"].as_str() != Some("sha256")
        || spec["payloadHash"]["value"].as_str() != Some(payload_hash.as_str())
    {
        return Err("its log entry records another payload".into());
    }
    let matches = match spec["signatures"].as_array().map(Vec::as_slice) {
        Some([one]) => {
            let sig = b64(one["signature"].as_str().unwrap_or_default()).ok();
            let verifier = b64(one["verifier"].as_str().unwrap_or_default())
                .ok()
                .and_then(|pem_bytes| String::from_utf8(pem_bytes).ok())
                .and_then(|text| pem_der(&text).ok());
            sig.as_deref() == Some(signature) && verifier.as_deref() == Some(leaf)
        }
        _ => false,
    };
    if !matches {
        return Err("its log entry records another signature or certificate".into());
    }
    Ok(integrated_time)
}

/// The DER bytes of a PEM certificate, or an error.
fn pem_der(text: &str) -> Result<Vec<u8>, String> {
    let body: String = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("-----"))
        .collect();
    b64(&body)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Check that `leaf` is signed by the first certificate of `chain`, each
/// one by the next, and that every certificate is valid at `at`.
fn chained(leaf: &Cert, chain: &[Cert], at: i64) -> Result<(), String> {
    let mut child = leaf;
    for (depth, issuer) in chain.iter().enumerate() {
        if child.issuer != issuer.subject {
            return Err(if depth == 0 {
                "the signing certificate was not issued by the pinned Fulcio".into()
            } else {
                "the pinned certificate chain is broken".into()
            });
        }
        issuer
            .key
            .verify_with(&child.signature_algorithm, &child.tbs, &child.signature)
            .map_err(|()| {
                if depth == 0 {
                    "the signing certificate's signature is not the pinned Fulcio's".to_string()
                } else {
                    "the pinned certificate chain is broken".to_string()
                }
            })?;
        child = issuer;
    }
    for cert in std::iter::once(leaf).chain(chain) {
        if at < cert.not_before || at > cert.not_after {
            return Err("a certificate was not valid when the log integrated the entry".into());
        }
    }
    leaf.code_signing()
}

// OIDs, as their DER content bytes.
const EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
const KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];
const SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];
const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
const EXTENDED_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x25];
const CODE_SIGNING: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x03];
/// The Fulcio arc 1.3.6.1.4.1.57264.1, followed by one byte: the field.
const FULCIO: &[u8] = &[0x2b, 0x06, 0x01, 0x04, 0x01, 0x83, 0xbf, 0x30, 0x01];

/// An ECDSA public key of a curve the verifier knows.
struct PublicKey {
    curve: Curve,
    point: Vec<u8>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Curve {
    P256,
    P384,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hash {
    Sha256,
    Sha384,
}

impl PublicKey {
    /// A DER SubjectPublicKeyInfo of an EC key on P-256 or P-384.
    fn from_spki(der: &[u8]) -> Result<PublicKey, String> {
        let mut outer = Der::new(der);
        let spki = outer.expect(SEQUENCE)?;
        outer.end()?;
        PublicKey::from_spki_content(spki)
    }
    fn from_spki_content(content: &[u8]) -> Result<PublicKey, String> {
        let mut spki = Der::new(content);
        let mut algorithm = Der::new(spki.expect(SEQUENCE)?);
        let bits = spki.expect(BIT_STRING)?;
        spki.end()?;
        if algorithm.expect(OID)? != EC_PUBLIC_KEY {
            return Err("not an EC public key".into());
        }
        let curve = match algorithm.expect(OID)? {
            P256 => Curve::P256,
            P384 => Curve::P384,
            _ => return Err("an EC key of an unknown curve".into()),
        };
        algorithm.end()?;
        match bits.split_first() {
            Some((0, point)) => Ok(PublicKey {
                curve,
                point: point.to_vec(),
            }),
            _ => Err("a malformed public key".into()),
        }
    }
    /// Verify an ASN.1 ECDSA `signature` of `message` with the hash the key
    /// pairs with by default (SHA-256 for P-256, SHA-384 for P-384).
    fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), ()> {
        let hash = match self.curve {
            Curve::P256 => Hash::Sha256,
            Curve::P384 => Hash::Sha384,
        };
        self.verify_with(&hash, message, signature)
    }
    fn verify_with(&self, hash: &Hash, message: &[u8], signature: &[u8]) -> Result<(), ()> {
        let algorithm: &'static dyn VerificationAlgorithm = match (self.curve, hash) {
            (Curve::P256, Hash::Sha256) => &signature::ECDSA_P256_SHA256_ASN1,
            (Curve::P256, Hash::Sha384) => &signature::ECDSA_P256_SHA384_ASN1,
            (Curve::P384, Hash::Sha256) => &signature::ECDSA_P384_SHA256_ASN1,
            (Curve::P384, Hash::Sha384) => &signature::ECDSA_P384_SHA384_ASN1,
        };
        UnparsedPublicKey::new(algorithm, &self.point)
            .verify(message, signature)
            .map_err(|_| ())
    }
}

/// The parts of an X.509 certificate the verifier reads.
struct Cert {
    /// The DER of `tbsCertificate`, which the issuer signed.
    tbs: Vec<u8>,
    signature_algorithm: Hash,
    signature: Vec<u8>,
    /// The DER of the issuer's and the subject's names.
    issuer: Vec<u8>,
    subject: Vec<u8>,
    not_before: i64,
    not_after: i64,
    key: PublicKey,
    /// Each extension: its OID, whether it is critical, its value.
    extensions: Vec<(Vec<u8>, bool, Vec<u8>)>,
}

impl Cert {
    fn parse(der: &[u8]) -> Result<Cert, String> {
        let mut outer = Der::new(der);
        let mut cert = Der::new(outer.expect(SEQUENCE)?);
        outer.end()?;
        let (tbs_content, tbs) = cert.expect_whole(SEQUENCE)?;
        let algorithm = signature_algorithm(cert.expect(SEQUENCE)?)?;
        let signature = match cert.expect(BIT_STRING)?.split_first() {
            Some((0, s)) => s.to_vec(),
            _ => return Err("a malformed certificate signature".into()),
        };
        cert.end()?;

        let mut tbs_der = Der::new(tbs_content);
        if tbs_der.peek() == Some(EXPLICIT_0) {
            tbs_der.expect(EXPLICIT_0)?;
        }
        tbs_der.expect(INTEGER)?;
        if signature_algorithm(tbs_der.expect(SEQUENCE)?)? != algorithm {
            return Err("the certificate's two signature algorithms differ".into());
        }
        let (_, issuer) = tbs_der.expect_whole(SEQUENCE)?;
        let mut validity = Der::new(tbs_der.expect(SEQUENCE)?);
        let not_before = validity.time()?;
        let not_after = validity.time()?;
        validity.end()?;
        let (_, subject) = tbs_der.expect_whole(SEQUENCE)?;
        let key = PublicKey::from_spki_content(tbs_der.expect(SEQUENCE)?)?;
        let mut extensions = Vec::new();
        while let Some(tag) = tbs_der.peek() {
            let content = tbs_der.expect(tag)?;
            if tag != EXPLICIT_3 {
                continue; // issuerUniqueID, subjectUniqueID
            }
            let mut wrapper = Der::new(content);
            let mut list = Der::new(wrapper.expect(SEQUENCE)?);
            wrapper.end()?;
            while list.peek().is_some() {
                let mut ext = Der::new(list.expect(SEQUENCE)?);
                let oid = ext.expect(OID)?.to_vec();
                let critical = if ext.peek() == Some(BOOLEAN) {
                    ext.expect(BOOLEAN)? != [0]
                } else {
                    false
                };
                let value = ext.expect(OCTET_STRING)?.to_vec();
                ext.end()?;
                extensions.push((oid, critical, value));
            }
        }
        Ok(Cert {
            tbs: tbs.to_vec(),
            signature_algorithm: algorithm,
            signature,
            issuer: issuer.to_vec(),
            subject: subject.to_vec(),
            not_before,
            not_after,
            key,
            extensions,
        })
    }

    fn extension(&self, oid: &[u8]) -> Option<&[u8]> {
        self.extensions
            .iter()
            .find(|(o, _, _)| o == oid)
            .map(|(_, _, v)| v.as_slice())
    }

    /// Whether the certificate may sign code: its extended key usage names
    /// code signing, and it carries no critical extension the verifier does
    /// not read.
    fn code_signing(&self) -> Result<(), String> {
        for (oid, critical, _) in &self.extensions {
            let known = [
                KEY_USAGE,
                SUBJECT_ALT_NAME,
                BASIC_CONSTRAINTS,
                EXTENDED_KEY_USAGE,
            ];
            if *critical && !known.contains(&oid.as_slice()) {
                return Err("the signing certificate has an unknown critical extension".into());
            }
        }
        let usage = self
            .extension(EXTENDED_KEY_USAGE)
            .ok_or("the signing certificate is not for code signing")?;
        let mut outer = Der::new(usage);
        let mut list = Der::new(outer.expect(SEQUENCE)?);
        while list.peek().is_some() {
            if list.expect(OID)? == CODE_SIGNING {
                return Ok(());
            }
        }
        Err("the signing certificate is not for code signing".into())
    }

    /// The Fulcio identity the certificate carries.
    fn identity(&self) -> Result<Identity, String> {
        let names = self
            .extension(SUBJECT_ALT_NAME)
            .ok_or("the signing certificate names no identity")?;
        let mut outer = Der::new(names);
        let mut list = Der::new(outer.expect(SEQUENCE)?);
        let mut uris = Vec::new();
        while let Some(tag) = list.peek() {
            let value = list.expect(tag)?;
            if tag == URI {
                uris.push(String::from_utf8(value.to_vec()).map_err(|e| e.to_string())?);
            }
        }
        let san = match &uris[..] {
            [one] => one.clone(),
            _ => return Err("the signing certificate does not name exactly one URI".into()),
        };
        // Fulcio's v2 extensions hold a DER UTF8String.
        let field = |n: u8| -> Result<Option<String>, String> {
            let oid = [FULCIO, &[n]].concat();
            let Some(value) = self.extension(&oid) else {
                return Ok(None);
            };
            let mut der = Der::new(value);
            let text = der.expect(UTF8_STRING)?;
            der.end()?;
            String::from_utf8(text.to_vec())
                .map(Some)
                .map_err(|e| e.to_string())
        };
        Ok(Identity {
            san,
            issuer: field(8)?,
            runner_environment: field(11)?,
            source_repository: field(12)?,
            source_digest: field(13)?,
            source_ref: field(14)?,
        })
    }
}

fn signature_algorithm(content: &[u8]) -> Result<Hash, String> {
    let mut der = Der::new(content);
    let hash = match der.expect(OID)? {
        ECDSA_SHA256 => Hash::Sha256,
        ECDSA_SHA384 => Hash::Sha384,
        _ => return Err("a certificate signed with an unknown algorithm".into()),
    };
    der.end()?;
    Ok(hash)
}

const BOOLEAN: u8 = 0x01;
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OID: u8 = 0x06;
const UTF8_STRING: u8 = 0x0c;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;
const SEQUENCE: u8 = 0x30;
const URI: u8 = 0x86;
const EXPLICIT_0: u8 = 0xa0;
const EXPLICIT_3: u8 = 0xa3;

/// A reader of DER: one tag byte (no high tag numbers), a definite length.
struct Der<'a> {
    rest: &'a [u8],
}

impl<'a> Der<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Der { rest: bytes }
    }
    fn peek(&self) -> Option<u8> {
        self.rest.first().copied()
    }
    /// The next element's content, which must have the tag `tag`.
    fn expect(&mut self, tag: u8) -> Result<&'a [u8], String> {
        self.expect_whole(tag).map(|(content, _)| content)
    }
    /// The next element's content and its whole encoding.
    fn expect_whole(&mut self, tag: u8) -> Result<(&'a [u8], &'a [u8]), String> {
        let bad = || "malformed DER".to_string();
        let whole = self.rest;
        let (&found, rest) = whole.split_first().ok_or_else(bad)?;
        if found != tag {
            return Err(format!("DER: expected tag {tag:#04x}, found {found:#04x}"));
        }
        let (&first, rest) = rest.split_first().ok_or_else(bad)?;
        let (len, rest) = if first < 0x80 {
            (usize::from(first), rest)
        } else {
            let n = usize::from(first & 0x7f);
            if n == 0 || n > 4 || rest.len() < n || rest[0] == 0 {
                return Err(bad());
            }
            let len = rest[..n]
                .iter()
                .fold(0usize, |len, &b| (len << 8) | usize::from(b));
            if len < 0x80 {
                return Err(bad());
            }
            (len, &rest[n..])
        };
        if rest.len() < len {
            return Err(bad());
        }
        let header = whole.len() - rest.len();
        self.rest = &rest[len..];
        Ok((&rest[..len], &whole[..header + len]))
    }
    fn end(&self) -> Result<(), String> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err("trailing DER data".into())
        }
    }
    /// A UTCTime or GeneralizedTime in UTC (`…Z`), as Unix seconds.
    fn time(&mut self) -> Result<i64, String> {
        let bad = || "a malformed certificate time".to_string();
        let (text, year) = match self.peek() {
            Some(UTC_TIME) => {
                let text = self.expect(UTC_TIME)?;
                let yy: i32 = digits(text.get(..2).ok_or_else(bad)?).ok_or_else(bad)?;
                (&text[2..], if yy < 50 { 2000 + yy } else { 1900 + yy })
            }
            Some(GENERALIZED_TIME) => {
                let text = self.expect(GENERALIZED_TIME)?;
                let yyyy: i32 = digits(text.get(..4).ok_or_else(bad)?).ok_or_else(bad)?;
                (&text[4..], yyyy)
            }
            _ => return Err(bad()),
        };
        if text.len() != 11 || text[10] != b'Z' {
            return Err(bad());
        }
        let part = |i: usize| digits::<u8>(&text[i..i + 2]).ok_or_else(bad);
        let month = time::Month::try_from(part(0)?).map_err(|_| bad())?;
        let date = time::Date::from_calendar_date(year, month, part(2)?).map_err(|_| bad())?;
        let at = date
            .with_hms(part(4)?, part(6)?, part(8)?)
            .map_err(|_| bad())?;
        Ok(at.assume_utc().unix_timestamp())
    }
}

fn digits<T: std::str::FromStr>(bytes: &[u8]) -> Option<T> {
    if !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

/// A test Sigstore: a Fulcio CA, a Rekor key, and a signer that makes
/// bundles they verify. The update tests sign their bundles with it.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{
        ECDSA_P256_SHA256_ASN1_SIGNING, ECDSA_P384_SHA384_ASN1_SIGNING, EcdsaKeyPair, KeyPair,
    };

    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let n = content.len();
        if n < 0x80 {
            out.push(n as u8);
        } else {
            let bytes: Vec<u8> = n
                .to_be_bytes()
                .into_iter()
                .skip_while(|&b| b == 0)
                .collect();
            out.push(0x80 | bytes.len() as u8);
            out.extend(bytes);
        }
        out.extend_from_slice(content);
        out
    }
    fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
        tlv(SEQUENCE, &parts.concat())
    }
    fn oid(bytes: &[u8]) -> Vec<u8> {
        tlv(OID, bytes)
    }
    fn name(cn: &str) -> Vec<u8> {
        // CN = cn
        let attr = seq(&[oid(&[0x55, 0x04, 0x03]), tlv(UTF8_STRING, cn.as_bytes())]);
        seq(&[tlv(0x31, &attr)])
    }
    fn generalized(unix: i64) -> Vec<u8> {
        let t = time::OffsetDateTime::from_unix_timestamp(unix).unwrap();
        let text = format!(
            "{:04}{:02}{:02}{:02}{:02}{:02}Z",
            t.year(),
            u8::from(t.month()),
            t.day(),
            t.hour(),
            t.minute(),
            t.second()
        );
        tlv(GENERALIZED_TIME, text.as_bytes())
    }
    fn spki(key: &EcdsaKeyPair, curve: &[u8]) -> Vec<u8> {
        let mut bits = vec![0];
        bits.extend_from_slice(key.public_key().as_ref());
        seq(&[
            seq(&[oid(EC_PUBLIC_KEY), oid(curve)]),
            tlv(BIT_STRING, &bits),
        ])
    }
    fn extension(id: &[u8], critical: bool, value: Vec<u8>) -> Vec<u8> {
        let mut parts = vec![oid(id)];
        if critical {
            parts.push(tlv(BOOLEAN, &[0xff]));
        }
        parts.push(tlv(OCTET_STRING, &value));
        seq(&parts)
    }
    fn key(alg: &'static ring::signature::EcdsaSigningAlgorithm) -> EcdsaKeyPair {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        EcdsaKeyPair::from_pkcs8(alg, pkcs8.as_ref(), &rng).unwrap()
    }
    fn sign(key: &EcdsaKeyPair, message: &[u8]) -> Vec<u8> {
        key.sign(&SystemRandom::new(), message)
            .unwrap()
            .as_ref()
            .to_vec()
    }

    /// A certificate signed by `issuer_key`, P-384 with SHA-384.
    fn certificate(
        issuer: &str,
        issuer_key: &EcdsaKeyPair,
        subject: &str,
        subject_spki: Vec<u8>,
        validity: (i64, i64),
        extensions: Vec<Vec<u8>>,
    ) -> Vec<u8> {
        let algorithm = seq(&[oid(ECDSA_SHA384)]);
        let mut tbs = vec![
            tlv(EXPLICIT_0, &tlv(INTEGER, &[2])),
            tlv(INTEGER, &[0x01, 0x23]),
            algorithm.clone(),
            name(issuer),
            seq(&[generalized(validity.0), generalized(validity.1)]),
            name(subject),
            subject_spki,
        ];
        if !extensions.is_empty() {
            tbs.push(tlv(EXPLICIT_3, &seq(&extensions)));
        }
        let tbs = seq(&tbs);
        let mut bits = vec![0];
        bits.extend(sign(issuer_key, &tbs));
        seq(&[tbs, algorithm, tlv(BIT_STRING, &bits)])
    }

    /// How a test signer departs from an honest Sigstore.
    #[derive(Clone, Default)]
    pub struct Forgery {
        /// Sign the envelope with a key other than the certificate's.
        pub other_key: bool,
        /// Leave the envelope with no signature.
        pub unsigned: bool,
        /// Issue the certificate from a CA outside the trust.
        pub foreign_ca: bool,
        /// Sign the inclusion promise with a key other than the log's.
        pub foreign_log: bool,
        /// Omit the inclusion promise.
        pub no_promise: bool,
        /// Record another payload in the log entry.
        pub other_logged_payload: bool,
        /// Integrate the entry after the certificate expired.
        pub expired: bool,
    }

    /// A test Sigstore.
    pub struct TestSigstore {
        root_der: Vec<u8>,
        intermediate: EcdsaKeyPair,
        intermediate_der: Vec<u8>,
        rekor: EcdsaKeyPair,
        rekor_spki: Vec<u8>,
    }

    /// When the test log integrates an entry.
    pub const INTEGRATED: i64 = 1_797_982_980;

    impl TestSigstore {
        pub fn new() -> Self {
            let root = key(&ECDSA_P384_SHA384_ASN1_SIGNING);
            let intermediate = key(&ECDSA_P384_SHA384_ASN1_SIGNING);
            let rekor = key(&ECDSA_P256_SHA256_ASN1_SIGNING);
            let years = (INTEGRATED - 3 * 365 * 86400, INTEGRATED + 3 * 365 * 86400);
            let root_der = certificate(
                "test-root",
                &root,
                "test-root",
                spki(&root, P384),
                years,
                vec![],
            );
            let intermediate_der = certificate(
                "test-root",
                &root,
                "test-intermediate",
                spki(&intermediate, P384),
                years,
                vec![],
            );
            let rekor_spki = spki(&rekor, P256);
            TestSigstore {
                root_der,
                intermediate,
                intermediate_der,
                rekor,
                rekor_spki,
            }
        }

        pub fn trust(&self) -> Trust {
            Trust::new(
                &[self.intermediate_der.clone(), self.root_der.clone()],
                &self.rekor_spki,
            )
            .unwrap()
        }

        /// A bundle of `payload` (an in-toto statement) signed by a
        /// certificate issued to `identity`, as `forgery` departs from it.
        pub fn bundle(&self, payload: &[u8], identity: &Identity, forgery: &Forgery) -> Value {
            let payload_type = "application/vnd.in-toto+json";
            let leaf_key = key(&ECDSA_P256_SHA256_ASN1_SIGNING);
            let fulcio = |n: u8, value: &Option<String>| {
                value.as_ref().map(|v| {
                    extension(
                        &[FULCIO, &[n]].concat(),
                        false,
                        tlv(UTF8_STRING, v.as_bytes()),
                    )
                })
            };
            let mut extensions = vec![
                extension(KEY_USAGE, true, tlv(BIT_STRING, &[0x07, 0x80])),
                extension(EXTENDED_KEY_USAGE, false, seq(&[oid(CODE_SIGNING)])),
                extension(
                    SUBJECT_ALT_NAME,
                    true,
                    seq(&[tlv(URI, identity.san.as_bytes())]),
                ),
            ];
            extensions.extend(
                [
                    fulcio(8, &identity.issuer),
                    fulcio(11, &identity.runner_environment),
                    fulcio(12, &identity.source_repository),
                    fulcio(13, &identity.source_digest),
                    fulcio(14, &identity.source_ref),
                ]
                .into_iter()
                .flatten(),
            );
            // A foreign CA takes the trusted intermediate's name, not its key.
            let foreign_ca;
            let issuer_key = if forgery.foreign_ca {
                foreign_ca = key(&ECDSA_P384_SHA384_ASN1_SIGNING);
                &foreign_ca
            } else {
                &self.intermediate
            };
            let validity = if forgery.expired {
                (INTEGRATED - 1200, INTEGRATED - 600)
            } else {
                (INTEGRATED - 300, INTEGRATED + 300)
            };
            let leaf = certificate(
                "test-intermediate",
                issuer_key,
                "",
                spki(&leaf_key, P256),
                validity,
                extensions,
            );
            let signer = if forgery.other_key {
                key(&ECDSA_P256_SHA256_ASN1_SIGNING)
            } else {
                leaf_key
            };
            let signature = sign(&signer, &pae(payload_type, payload));
            let enc = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
            let leaf_pem = format!(
                "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
                enc(&leaf)
            );
            let logged_payload = if forgery.other_logged_payload {
                b"another payload".to_vec()
            } else {
                payload.to_vec()
            };
            let record = serde_json::json!({
                "apiVersion": "0.0.1",
                "kind": "dsse",
                "spec": {
                    "envelopeHash": {"algorithm": "sha256", "value": "00"},
                    "payloadHash": {
                        "algorithm": "sha256",
                        "value": format!("{:x}", Sha256::digest(&logged_payload)),
                    },
                    "signatures": [{
                        "signature": enc(&signature),
                        "verifier": enc(leaf_pem.as_bytes()),
                    }],
                },
            });
            let body = enc(record.to_string().as_bytes());
            let log_id: [u8; 32] = Sha256::digest(&self.rekor_spki).into();
            let log_index = 42;
            let promised = serde_json::json!({
                "body": body,
                "integratedTime": INTEGRATED,
                "logID": hex(&log_id),
                "logIndex": log_index,
            });
            let foreign_log;
            let log_key = if forgery.foreign_log {
                foreign_log = key(&ECDSA_P256_SHA256_ASN1_SIGNING);
                &foreign_log
            } else {
                &self.rekor
            };
            let mut entry = serde_json::json!({
                "logIndex": log_index.to_string(),
                "logId": {"keyId": enc(&log_id)},
                "kindVersion": {"kind": "dsse", "version": "0.0.1"},
                "integratedTime": INTEGRATED.to_string(),
                "inclusionPromise": {
                    "signedEntryTimestamp": enc(&sign(log_key, promised.to_string().as_bytes())),
                },
                "canonicalizedBody": body,
            });
            if forgery.no_promise {
                entry.as_object_mut().unwrap().remove("inclusionPromise");
            }
            let signatures = if forgery.unsigned {
                serde_json::json!([])
            } else {
                serde_json::json!([{"sig": enc(&signature)}])
            };
            serde_json::json!({
                "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
                "verificationMaterial": {
                    "tlogEntries": [entry],
                    "certificate": {"rawBytes": enc(&leaf)},
                },
                "dsseEnvelope": {
                    "payload": enc(payload),
                    "payloadType": payload_type,
                    "signatures": signatures,
                },
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn der_lengths_must_be_definite_minimal_and_within_the_input() {
        assert_eq!(
            Der::new(&[0x04, 0x01, 0xaa]).expect(OCTET_STRING),
            Ok(&[0xaa][..])
        );
        let long: Vec<u8> = [&[0x04, 0x81, 0x80][..], &[7; 0x80]].concat();
        assert_eq!(Der::new(&long).expect(OCTET_STRING).unwrap().len(), 0x80);
        for broken in [
            &[0x04, 0x80, 0x00, 0x00][..], // indefinite
            &[0x04, 0x81, 0x01, 0xaa][..], // long form of a short length
            &[0x04, 0x82, 0x00, 0x80][..], // a leading zero
            &[0x04, 0x02, 0xaa][..],       // past the end
            &[0x02, 0x01, 0xaa][..],       // another tag
        ] {
            assert!(Der::new(broken).expect(OCTET_STRING).is_err(), "{broken:?}");
        }
    }

    #[test]
    fn certificate_times_read_as_unix_seconds() {
        let time = |tag: u8, text: &str| {
            let der = [&[tag, text.len() as u8][..], text.as_bytes()].concat();
            Der::new(&der).time()
        };
        assert_eq!(
            time(UTC_TIME, concat!("261222", "234300Z")),
            Ok(1_797_982_980)
        );
        assert_eq!(
            time(GENERALIZED_TIME, concat!("20261222", "234300Z")),
            Ok(1_797_982_980)
        );
        assert_eq!(
            time(UTC_TIME, concat!("491231", "235959Z")),
            Ok(2_524_607_999)
        );
        assert!(time(UTC_TIME, concat!("261222", "234300+0100")).is_err());
        assert!(time(UTC_TIME, concat!("261322", "234300Z")).is_err());
    }

    #[test]
    fn the_pinned_public_good_trust_is_sigstores() {
        let trust = Trust::public_good();
        // The log id Rekor's entries name (`logId.keyId`).
        assert_eq!(
            base64::engine::general_purpose::STANDARD.encode(trust.rekor_id),
            "wNI9atQGlz+VWfO6LRygH4QUfY/8W4RFwiT5i5WRgB0="
        );
        assert_eq!(trust.chain.len(), 2);
        assert!(trust.chain.iter().all(|c| c.key.curve == Curve::P384));
        // The intermediate is the root's.
        assert_eq!(trust.chain[0].issuer, trust.chain[1].subject);
        let (intermediate, root) = (&trust.chain[0], &trust.chain[1]);
        assert!(
            root.key
                .verify_with(
                    &intermediate.signature_algorithm,
                    &intermediate.tbs,
                    &intermediate.signature
                )
                .is_ok()
        );
    }
}
