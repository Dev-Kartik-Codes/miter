use std::fs;
use std::path::{Path, PathBuf};

/// Full FIPS 180-4 SHA-256 implemented in pure safe Rust (zero external dependencies).
/// Used for canonical, domain-tagged, length-framed, stat-free query cache keys.
/// Directly closes Rattle's stale-cache / order-sensitive-axiom soundness holes
/// by binding every entry to compiler version, target, flags, and full source digest.
pub struct Sha256 {
    h: [u32; 8],
    buf: Vec<u8>,
    bit_len: u64,
}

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

impl Sha256 {
    pub fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: Vec::with_capacity(64),
            bit_len: 0,
        }
    }

    /// Domain-tagged, length-framed feed so concatenation collisions are impossible.
    pub fn update_framed(&mut self, tag: u8, bytes: &[u8]) {
        self.update(&[tag]);
        self.update(&(bytes.len() as u64).to_le_bytes());
        self.update(bytes);
    }

    pub fn update(&mut self, data: &[u8]) {
        self.bit_len = self.bit_len.wrapping_add((data.len() as u64) * 8);
        self.buf.extend_from_slice(data);
        while self.buf.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&self.buf[..64]);
            self.buf.drain(..64);
            self.compress(&block);
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        self.h[0] = self.h[0].wrapping_add(a);
        self.h[1] = self.h[1].wrapping_add(b);
        self.h[2] = self.h[2].wrapping_add(c);
        self.h[3] = self.h[3].wrapping_add(d);
        self.h[4] = self.h[4].wrapping_add(e);
        self.h[5] = self.h[5].wrapping_add(f);
        self.h[6] = self.h[6].wrapping_add(g);
        self.h[7] = self.h[7].wrapping_add(h);
    }

    pub fn finalize_hex(mut self) -> String {
        self.buf.push(0x80);
        while (self.buf.len() % 64) != 56 {
            self.buf.push(0);
        }
        self.buf.extend_from_slice(&self.bit_len.to_be_bytes());
        while self.buf.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&self.buf[..64]);
            self.buf.drain(..64);
            self.compress(&block);
        }
        let mut s = String::with_capacity(64);
        for word in self.h {
            s.push_str(&format!("{:08x}", word));
        }
        s
    }
}

pub const COMPILER_ID: &str = "miterc-0.2.0-frontier";
pub const CACHE_DOMAIN: &str = "miter.check.v2";

pub fn compute_query_key(src: &str, mode: &str, target: &str) -> String {
    let mut h = Sha256::new();
    h.update_framed(0x01, CACHE_DOMAIN.as_bytes());
    h.update_framed(0x02, COMPILER_ID.as_bytes());
    h.update_framed(0x03, target.as_bytes());
    h.update_framed(0x04, mode.as_bytes());
    h.update_framed(0x05, src.as_bytes());
    h.finalize_hex()
}

pub fn cache_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{}.verdict", key))
}

pub fn lookup(dir: &Path, key: &str) -> Option<String> {
    fs::read_to_string(cache_path(dir, key)).ok()
}

pub fn store(dir: &Path, key: &str, payload: &str) {
    if fs::create_dir_all(dir).is_ok() {
        let tmp = dir.join(format!("{}.tmp", key));
        let dst = cache_path(dir, key);
        if fs::write(&tmp, payload).is_ok() {
            let _ = fs::rename(&tmp, &dst);
        }
    }
}
