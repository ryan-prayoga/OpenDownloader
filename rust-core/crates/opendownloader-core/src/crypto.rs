//! Dekripsi segmen HLS AES-128-CBC (padding PKCS#7), sesuai RFC 8216 bagian 4.3.2.4.
//! Ini enkripsi biasa dengan kunci yang disajikan playlist, bukan DRM.

use crate::error::{Error, Result};

pub fn decrypt_aes128_cbc(ciphertext: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Result<Vec<u8>> {
    use aes::Aes128;
    use cbc::cipher::{block_padding::Pkcs7, BlockModeDecrypt, KeyIvInit};

    let broken = || Error::InvalidResponse("encrypted segment is damaged or the key is wrong".to_owned());
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(16) {
        return Err(broken());
    }
    cbc::Decryptor::<Aes128>::new(key.into(), iv.into())
        .decrypt_padded_vec::<Pkcs7>(ciphertext)
        .map_err(|_| broken())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::Aes128;
    use cbc::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};

    const KEY: [u8; 16] = [0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f, 0x3c];
    const IV: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

    fn encrypt(plain: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Vec<u8> {
        cbc::Encryptor::<Aes128>::new(key.into(), iv.into()).encrypt_padded_vec::<Pkcs7>(plain)
    }

    #[test]
    fn matches_the_nist_cbc_aes128_vector() {
        // NIST SP 800-38A F.2.1, blok pertama.
        let plain = [0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93, 0x17, 0x2a];
        let cipher = encrypt(&plain, &KEY, &IV);
        assert_eq!(&cipher[..16], &[0x76, 0x49, 0xab, 0xac, 0x81, 0x19, 0xb2, 0x46, 0xce, 0xe9, 0x8e, 0x9b, 0x12, 0xe9, 0x19, 0x7d]);
        assert_eq!(decrypt_aes128_cbc(&cipher, &KEY, &IV).unwrap(), plain);
    }

    #[test]
    fn roundtrips_every_padding_length_and_a_large_segment() {
        for len in [0usize, 1, 15, 16, 17, 31, 32, 188 * 100, 1_000_003] {
            let plain: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();
            let cipher = encrypt(&plain, &KEY, &IV);
            assert_eq!(decrypt_aes128_cbc(&cipher, &KEY, &IV).unwrap(), plain, "len={len}");
        }
    }

    #[test]
    fn the_iv_matters() {
        let plain = vec![7u8; 64];
        let cipher = encrypt(&plain, &KEY, &IV);
        let other = decrypt_aes128_cbc(&cipher, &KEY, &[9; 16]);
        // IV salah merusak blok pertama saja; hasilnya tidak boleh sama dengan aslinya.
        assert_ne!(other.ok(), Some(plain));
    }

    #[test]
    fn malformed_ciphertext_is_an_error_not_a_panic() {
        assert!(decrypt_aes128_cbc(&[], &KEY, &IV).is_err(), "kosong");
        assert!(decrypt_aes128_cbc(&[1u8; 15], &KEY, &IV).is_err(), "bukan kelipatan 16");
        assert!(decrypt_aes128_cbc(&[1u8; 33], &KEY, &IV).is_err());
        // Blok acak hampir pasti padding-nya tidak valid.
        let mut bad = encrypt(b"hello world", &KEY, &IV);
        *bad.last_mut().unwrap() ^= 0xff;
        let r = decrypt_aes128_cbc(&bad, &KEY, &IV);
        assert!(r.is_err() || r.unwrap() != b"hello world");
    }
}
