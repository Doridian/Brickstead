//! What the website says is the newest release (`/update.json`, made by
//! `tools/release/finish.sh`), and whether it's really ours: signed with a
//! key that only our release workflow can use.

use std::collections::BTreeMap;

use brickstead_common::auth::{unhex, unhex_all};
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use serde::Deserialize;

/// The keys a release may be signed with, as uncompressed points in hex: the
/// one in use, and a spare that's kept offline, should that one be lost or
/// not ours alone any more. (`tools/release/azure-setup.sh` makes both.)
const KEYS: &[&str] = match option_env!("BRICKSTEAD_UPDATE_KEY") {
    // For trying it out, with a build that takes no others.
    Some(key) => &[key],
    None => &[
        "041b80ac4d7efa80c0496ce8eab96da968f644fce41c91ecd0ac140a4be2729db50948be8eee042ed82923f1d66d953ca0c310d1b3295872d531c133c67a5f32b5",
        "04d3b21faa634685f685c7ff74ddbcfd14dcd06d5210c9eef6efbe4b51d71c33d1f2d1435bf88455249ddee386681b815d2d159165e63e4e70f73e4a4e5151cb4a",
    ],
};

/// What's signed starts with this, so no other signature will do.
const PURPOSE: &str = "brickstead release\n";

/// `/update.json`.
#[derive(Deserialize)]
pub struct Signed {
    /// A [`Release`], as it was signed.
    release: String,
    /// ECDSA over P-256 and SHA-256: r and s, in hex.
    signature: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Release {
    pub version: String,
    /// The game for each system: `windows` and `linux`.
    pub files: BTreeMap<String, File>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct File {
    pub url: String,
    pub size: u64,
    /// In hex.
    sha256: String,
}

impl File {
    pub fn hash(&self) -> Option<[u8; 32]> {
        unhex(&self.sha256)
    }
}

impl Signed {
    /// What's signed, if it's by us.
    pub fn open(&self) -> Result<Release, String> {
        self.open_with(KEYS)
    }

    fn open_with(&self, keys: &[&str]) -> Result<Release, String> {
        let signature = unhex::<64>(&self.signature)
            .and_then(|s| Signature::from_slice(&s).ok())
            .ok_or("its signature makes no sense")?;
        let text = format!("{PURPOSE}{}", self.release);
        let ours = keys.iter().any(|key| {
            let key = unhex_all(key).and_then(|k| VerifyingKey::from_sec1_bytes(&k).ok());
            key.is_some_and(|k| k.verify(text.as_bytes(), &signature).is_ok())
        });
        if !ours {
            return Err("it isn't signed by us".into());
        }
        serde_json::from_str(&self.release).map_err(|e| format!("it makes no sense: {e}"))
    }
}

/// Whether version `a` is newer than `b`. What isn't three numbers isn't.
pub fn is_newer(a: &str, b: &str) -> bool {
    let read = |v: &str| {
        let mut parts = v.split('.').map(|n| n.parse::<u32>().ok());
        let version = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(version)
    };
    matches!((read(a), read(b)), (Some(a), Some(b)) if a > b)
}

#[cfg(test)]
mod tests {
    use brickstead_common::auth::hex;
    use p256::ecdsa::SigningKey;
    use p256::ecdsa::signature::Signer;

    use super::*;

    fn key(n: u8) -> (SigningKey, String) {
        let key = SigningKey::from_slice(&[n; 32]).unwrap();
        let public = hex(key.verifying_key().to_sec1_point(false).as_bytes());
        (key, public)
    }

    fn sign(key: &SigningKey, purpose: &str, release: &str) -> Signed {
        let signature: Signature = key.sign(format!("{purpose}{release}").as_bytes());
        Signed {
            release: release.into(),
            signature: hex(&signature.to_bytes()),
        }
    }

    const RELEASE: &str = r#"{"version":"1.2.3","files":{"linux":{"url":"https://a/b",
        "size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}}}"#;

    #[test]
    fn a_release_has_to_be_signed_by_one_of_our_keys() {
        let ((ours, a), (spare, b), (other, _)) = (key(1), key(2), key(3));
        let keys = [a.as_str(), b.as_str()];
        for k in [&ours, &spare] {
            let release = sign(k, PURPOSE, RELEASE).open_with(&keys).unwrap();
            assert_eq!(release.version, "1.2.3");
            assert!(release.files["linux"].hash().is_some());
        }
        assert!(sign(&other, PURPOSE, RELEASE).open_with(&keys).is_err());
        assert!(sign(&ours, "", RELEASE).open_with(&keys).is_err());
        assert!(sign(&ours, PURPOSE, RELEASE).open_with(&[]).is_err());
        let mut changed = sign(&ours, PURPOSE, RELEASE);
        changed.release = RELEASE.replace("https://a", "https://b");
        assert!(changed.open_with(&keys).is_err());
        changed.signature = "nonsense".into();
        assert!(changed.open_with(&keys).is_err());
    }

    #[test]
    fn the_keys_in_the_game_are_keys() {
        for key in KEYS {
            let point = unhex_all(key).unwrap();
            assert!(VerifyingKey::from_sec1_bytes(&point).is_ok(), "{key}");
        }
    }

    #[test]
    fn only_a_higher_version_is_newer() {
        assert!(is_newer("0.10.0", "0.9.9") && is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.3.1", "0.3.1") && !is_newer("0.3.0", "0.3.1"));
        assert!(!is_newer("1.0", "0.3.1") && !is_newer("1.0.0-rc1", "0.3.1"));
        assert!(!is_newer("1.0.0.1", "0.3.1") && !is_newer("", "0.3.1"));
    }
}
