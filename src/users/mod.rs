use crate::{allowance::Scope, providers::Error};
use ring::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    rand::{SecureRandom, SystemRandom},
};
use zeroize::Zeroizing;
pub struct Sealed {
    pub nonce: [u8; 12],
    pub ciphertext: Vec<u8>,
}
pub struct ProviderCredentialService {
    key: LessSafeKey,
    version: u32,
}
fn aad(s: Scope, credential: u64, version: u32) -> Vec<u8> {
    serde_json::to_vec(&("relay.v1", s.user, s.provider, s.group, credential, version))
        .expect("serializable key")
}
impl ProviderCredentialService {
    // Caller unwraps the user's own data key in a trusted process.
    pub fn new(data_key: &[u8; 32], version: u32) -> Result<Self, Error> {
        let key = UnboundKey::new(&AES_256_GCM, data_key).map_err(|_| Error::Denied)?;
        Ok(Self {
            key: LessSafeKey::new(key),
            version,
        })
    }
    pub fn seal(&self, s: Scope, id: u64, secret: &[u8]) -> Result<Sealed, Error> {
        if secret.is_empty() || s.user == 0 {
            return Err(Error::Denied);
        }
        let mut nonce = [0u8; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| Error::Denied)?;
        let mut ciphertext = secret.to_vec();
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad(s, id, self.version)),
                &mut ciphertext,
            )
            .map_err(|_| Error::Denied)?;
        Ok(Sealed { nonce, ciphertext })
    }
    pub fn open(&self, s: Scope, id: u64, v: &Sealed) -> Result<Zeroizing<Vec<u8>>, Error> {
        let mut buf = Zeroizing::new(v.ciphertext.clone());
        let n = self
            .key
            .open_in_place(
                Nonce::assume_unique_for_key(v.nonce),
                Aad::from(aad(s, id, self.version)),
                &mut buf,
            )
            .map_err(|_| Error::Denied)?
            .len();
        buf.truncate(n);
        Ok(buf)
    }
    pub fn mask() -> &'static str {
        "••••••••"
    }
}
