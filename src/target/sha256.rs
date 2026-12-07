//! SHA-256 as FIPS 180-4 writes it, for the Mach-O UUID and the ad-hoc code signature.

/// The SHA-256 digest of `data`.
pub fn digest(data: &[u8]) -> [u8; 32] {
    let mut h = H0;
    let mut blocks = data.chunks_exact(64);
    for block in &mut blocks {
        compress(&mut h, block);
    }
    // Padding: 0x80, zeros up to 56 mod 64, then the bit length as a big-endian u64.
    let rest = blocks.remainder();
    let mut tail = [0u8; 128];
    tail[..rest.len()].copy_from_slice(rest);
    tail[rest.len()] = 0x80;
    let total = if rest.len() < 56 { 64 } else { 128 };
    let bits = (data.len() as u64).wrapping_mul(8);
    tail[total - 8..total].copy_from_slice(&bits.to_be_bytes());
    for block in tail[..total].chunks_exact(64) {
        compress(&mut h, block);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// FIPS 180-4 section 5.3.3: the initial hash value.
const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// FIPS 180-4 section 4.2.2: the round constants.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// FIPS 180-4 section 6.2.2: one 64-byte block.
fn compress(h: &mut [u32; 8], block: &[u8]) {
    let mut w = [0u32; 64];
    for (i, chunk) in block.chunks_exact(4).enumerate() {
        w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for t in 16..64 {
        let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
        let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
        w[t] = w[t - 16]
            .wrapping_add(s0)
            .wrapping_add(w[t - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for t in 0..64 {
        let big_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh
            .wrapping_add(big_s1)
            .wrapping_add(ch)
            .wrapping_add(K[t])
            .wrapping_add(w[t]);
        let big_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = big_s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
        *slot = slot.wrapping_add(v);
    }
}

#[cfg(test)]
mod tests {
    use super::digest;

    fn hex(d: &[u8]) -> String {
        d.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Byte `i` of the fixed test pattern.
    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| ((i * 7 + 3) % 251) as u8).collect()
    }

    #[test]
    fn nist_vectors() {
        let cases: [(&str, &str); 4] = [
            (
                "",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                "abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
                "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
            ),
        ];
        for (msg, want) in cases {
            assert_eq!(hex(&digest(msg.as_bytes())), want, "message {msg:?}");
        }
    }

    #[test]
    fn million_a() {
        let data = vec![b'a'; 1_000_000];
        assert_eq!(
            hex(&digest(&data)),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    /// Lengths 0 to 130 straddle the padding boundaries at 55, 56 and 64 and a second block.
    /// The value is `shasum -a 256` of a file holding, for each length, the `shasum -a 256`
    /// hex digest of that many bytes of the pattern, one per line (131 lines). The input files
    /// were written with printf, byte i being (i * 7 + 3) % 251.
    #[test]
    fn lengths_0_to_130_match_shasum() {
        let mut lines = String::new();
        for len in 0..=130 {
            lines.push_str(&hex(&digest(&pattern(len))));
            lines.push('\n');
        }
        assert_eq!(
            hex(&digest(lines.as_bytes())),
            "b742b907bdfa425972563f4dd85b767da758ae494afcd5b29a6ae04482c09108"
        );
    }

    /// The first 4 bytes of `shasum -a 256` of each pattern length 0 to 130, from the same
    /// files as the sweep above. A wrong digest names its length, which the one-line digest of
    /// digests cannot.
    const PREFIXES: [u32; 131] = [
        0xe3b0c442, 0x084fed08, 0x323b730f, 0x6ab0dba1, 0x42a146d9, 0xc0a7188b, 0xf3a8eb3d,
        0xab764db4, 0x0865c1be, 0x172f3d81, 0xaadd73eb, 0x74b55c9d, 0x756a3395, 0xda925975,
        0xa6a744ad, 0x98b03249, 0x9c94926d, 0xbbc485bd, 0x4929dcd4, 0xe22bd9f6, 0xcb0b638f,
        0xdd59e815, 0x7f5e1b73, 0x0c2227ce, 0x73281455, 0xfa9766ea, 0x5492dff8, 0x8876c611,
        0xa6940de8, 0x52bbbbd7, 0xf1eab075, 0x721f1b54, 0xab5f8b5c, 0x90f90857, 0xc2966908,
        0x02825099, 0xa7aba4ca, 0xda992be2, 0x65ad32a4, 0x8a250f26, 0x96d25d1a, 0x75045b27,
        0x455f0910, 0x60c81eae, 0x92901c03, 0xf5b22c8b, 0x14dec3c3, 0x16488a1b, 0x6c33464e,
        0x1ac08b58, 0x1a7c1aea, 0x0b34a87b, 0x3b1409b1, 0xd7070037, 0xc1791723, 0x1deace58,
        0x06dbe236, 0x011f4bce, 0x029df935, 0x27598ff8, 0xf9a1a9f6, 0xd3965959, 0x22b91ccd,
        0x47fb38b1, 0xdfa79872, 0xdd2eab5a, 0x1b9a7e55, 0x847ac373, 0xeb46f283, 0xc4f048b6,
        0x5132ae0e, 0x4e6b158a, 0x5b98413d, 0xb5759b58, 0xd89885b1, 0xf0696b73, 0xb961ae74,
        0x6432b419, 0x5eac1cc4, 0xe6f5730a, 0xbb81e6af, 0x42f882ae, 0x7c7670a6, 0xd493b07a,
        0x9134dde6, 0x94ca5a3b, 0x758963a5, 0x8acfb442, 0x42f4c65d, 0xa0a37917, 0x241ca9a6,
        0xefea960b, 0x9168c055, 0x4e2ef045, 0xba7ce610, 0x3d2e316f, 0x656c2acd, 0x9124f32f,
        0xb41aa01e, 0xa550f453, 0x8ccfe0e9, 0x8db60ba8, 0x1cc9efbb, 0x9a4ccdfc, 0x9fbe07c5,
        0x8c085f1b, 0x8302dd5e, 0xe63d17f9, 0x6055008f, 0x812ab6ec, 0x17fb7fee, 0x2ea23920,
        0xab7909f0, 0xa6e4d457, 0x572a01a4, 0x889ca3e6, 0x938baacb, 0x4f78bf72, 0xfb162af9,
        0xc6e0f435, 0x17eb8960, 0x8a9e7f67, 0x93d98574, 0x39ba73a4, 0x034b3f5e, 0x2cf57b78,
        0xa84eb1a9, 0x2409a159, 0x3a9c1e22, 0x956f5da9, 0xe3e9945a,
    ];

    #[test]
    fn each_length_0_to_130_matches_shasum_and_a_failure_names_its_length() {
        for (len, want) in PREFIXES.iter().enumerate() {
            let d = digest(&pattern(len));
            let got = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
            assert_eq!(got, *want, "the digest of {len} bytes");
        }
    }

    /// Spot values of the sweep, from the same `shasum -a 256` run, to name a failing length.
    #[test]
    fn sweep_spot_lengths() {
        assert_eq!(
            hex(&digest(&pattern(0))),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&digest(&pattern(56))),
            "06dbe23685750e4d3881ded95047abaf93fa8f9c5d3501dc57c717a72ff1398e"
        );
    }

    /// `shasum -a 256` of 4096 bytes of the same pattern.
    #[test]
    fn page_of_4096_bytes() {
        assert_eq!(
            hex(&digest(&pattern(4096))),
            "0d356260eaf09e3b3dc81a65b2ad2399aa7c4921c0274bd2cbb54c2a21c46e3b"
        );
    }
}
