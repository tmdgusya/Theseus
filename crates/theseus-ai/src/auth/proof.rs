//! The cryptography sign-ins need: random values, PKCE (RFC 7636), and the DPoP proofs Google
//! binds its refresh tokens to (RFC 9449).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::{Value, json};

use super::Secret;
use crate::error::AiError;

fn failed(what: &str) -> AiError {
    AiError::config(format!("sign-in: {what}"))
}

/// 32 random bytes, as text that is safe in a URL.
pub(super) fn random() -> Result<String, AiError> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| failed("the system gave no random bytes"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn sha256(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, text.as_bytes()))
}

/// The claims of a JWT. Not verified: both readers have it straight from the issuer over TLS.
pub(super) fn claims(jwt: &str) -> Option<Value> {
    let payload = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('='));
    serde_json::from_slice(&bytes.ok()?).ok()
}

/// A key pair that proves a token request comes from the machine that signed in.
pub(super) struct ProofKey {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
}

impl ProofKey {
    pub(super) fn generate() -> Result<ProofKey, AiError> {
        let made =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .map_err(|_| failed("no key pair could be made"))?;
        Self::from_pkcs8(made.as_ref().to_vec())
    }

    fn from_pkcs8(pkcs8: Vec<u8>) -> Result<ProofKey, AiError> {
        let pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            &pkcs8,
            &SystemRandom::new(),
        )
        .map_err(|_| failed("the stored key pair is damaged"))?;
        Ok(ProofKey { pair, pkcs8 })
    }

    pub(super) fn store(&self) -> Secret {
        Secret::new(URL_SAFE_NO_PAD.encode(&self.pkcs8))
    }

    pub(super) fn load(stored: &Secret) -> Result<ProofKey, AiError> {
        let pkcs8 = URL_SAFE_NO_PAD.decode(stored.expose());
        Self::from_pkcs8(pkcs8.map_err(|_| failed("the stored key pair is damaged"))?)
    }

    /// A proof for one POST to `url`, made at `iat` (Unix seconds).
    pub(super) fn prove(
        &self,
        url: &str,
        jti: &str,
        nonce: Option<&str>,
        iat: u64,
    ) -> Result<String, AiError> {
        // An uncompressed point: 4, then x and y, 32 bytes each.
        let point = self.pair.public_key().as_ref();
        let header = json!({"typ": "dpop+jwt", "alg": "ES256", "jwk": {
            "kty": "EC",
            "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&point[33..]),
        }});
        let mut payload = json!({"jti": jti, "htm": "POST", "htu": url, "iat": iat});
        if let Some(nonce) = nonce {
            payload["nonce"] = nonce.into();
        }
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(payload.to_string())
        );
        let signature = self
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .map_err(|_| failed("the proof could not be signed"))?;
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

#[cfg(test)]
mod tests {
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

    use super::*;

    #[test]
    fn a_challenge_is_the_one_in_rfc_7636() {
        assert_eq!(
            sha256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn a_proof_verifies_with_the_key_it_names_and_survives_storage() {
        let key = ProofKey::load(&ProofKey::generate().unwrap().store()).unwrap();
        let proof = key.prove("https://x/token", "id", Some("n"), 7).unwrap();
        let (input, signature) = proof.rsplit_once('.').unwrap();
        let header = input.split('.').next().unwrap();
        let header: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).unwrap()).unwrap();
        let mut point = vec![4];
        for part in ["x", "y"] {
            let part = header["jwk"][part].as_str().unwrap();
            point.extend(URL_SAFE_NO_PAD.decode(part).unwrap());
        }
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
            .verify(
                input.as_bytes(),
                &URL_SAFE_NO_PAD.decode(signature).unwrap(),
            )
            .unwrap();
        assert_eq!(
            claims(&proof).unwrap(),
            json!({"jti": "id", "htm": "POST", "htu": "https://x/token", "iat": 7, "nonce": "n"})
        );
    }
}
