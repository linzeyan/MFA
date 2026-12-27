"""Independent reference for the encrypted file format: Argon2id and
XChaCha20-Poly1305 from scratch, sealed into an `MFABACKP` envelope.

Shares no code with `mfa-core` and imports nothing outside the Python standard
library. A round trip through `mfa-core` cannot show that a file written by an
older build still opens: if a new version of the argon2 or chacha20poly1305
crate changed its output, both halves of the round trip would change together.
A file made here cannot.

Written from the published specs:

  * RFC 9106                    -- Argon2id, version 0x13
  * RFC 8439                    -- ChaCha20, Poly1305
  * draft-irtf-cfrg-xchacha-03  -- HChaCha20 and the 24-byte nonce

Usage:
    python3 -I tools/container_ref.py --check   # self-test against the specs
    python3 -I tools/container_ref.py           # print the Rust fixture (~10 s)
"""

import base64
import hashlib
import json
import struct
import sys

M32 = 0xFFFFFFFF
M64 = 0xFFFFFFFFFFFFFFFF

# ---------------------------------------------------------- Argon2id, RFC 9106


def blake2b(data, size=64):
    return hashlib.blake2b(data, digest_size=size).digest()


def le32(value):
    return struct.pack("<I", value)


def variable_hash(data, size):
    """H' (section 3.3)."""
    data = le32(size) + data
    if size <= 64:
        return blake2b(data, size)
    rounds = (size + 31) // 32 - 2
    block = blake2b(data)
    out = block[:32]
    for _ in range(rounds - 1):
        block = blake2b(block)
        out += block[:32]
    return out + blake2b(block, size - 32 * rounds)


def permute(v, idx):
    """P (section 3.6) over the sixteen words of `v` named by `idx`."""

    def mix(a, b, c, d):
        ia, ib, ic, id_ = idx[a], idx[b], idx[c], idx[d]
        va, vb, vc, vd = v[ia], v[ib], v[ic], v[id_]
        va = (va + vb + 2 * (va & M32) * (vb & M32)) & M64
        x = vd ^ va
        vd = (x >> 32) | ((x << 32) & M64)
        vc = (vc + vd + 2 * (vc & M32) * (vd & M32)) & M64
        x = vb ^ vc
        vb = (x >> 24) | ((x << 40) & M64)
        va = (va + vb + 2 * (va & M32) * (vb & M32)) & M64
        x = vd ^ va
        vd = (x >> 16) | ((x << 48) & M64)
        vc = (vc + vd + 2 * (vc & M32) * (vd & M32)) & M64
        x = vb ^ vc
        vb = (x >> 63) | ((x << 1) & M64)
        v[ia], v[ib], v[ic], v[id_] = va, vb, vc, vd

    mix(0, 4, 8, 12)
    mix(1, 5, 9, 13)
    mix(2, 6, 10, 14)
    mix(3, 7, 11, 15)
    mix(0, 5, 10, 15)
    mix(1, 6, 11, 12)
    mix(2, 7, 8, 13)
    mix(3, 4, 9, 14)


ROWS = [[16 * row + i for i in range(16)] for row in range(8)]
COLUMNS = [
    [16 * row + 2 * col + half for row in range(8) for half in range(2)]
    for col in range(8)
]


def compress(x, y):
    """G (section 3.5), on blocks held as 128 words."""
    r = [a ^ b for a, b in zip(x, y)]
    q = r[:]
    for idx in ROWS:
        permute(q, idx)
    for idx in COLUMNS:
        permute(q, idx)
    return [a ^ b for a, b in zip(q, r)]


def argon2id(password, salt, m_cost, t_cost, lanes, size, secret=b"", ad=b""):
    seed = b"".join(le32(n) for n in (lanes, size, m_cost, t_cost, 0x13, 2))
    for field in (password, salt, secret, ad):
        seed += le32(len(field)) + field
    h0 = blake2b(seed)

    segment = m_cost // (4 * lanes)
    columns = 4 * segment
    total = columns * lanes
    zero = [0] * 128
    memory = [[None] * columns for _ in range(lanes)]
    for lane in range(lanes):
        for col in range(2):
            raw = variable_hash(h0 + le32(col) + le32(lane), 1024)
            memory[lane][col] = list(struct.unpack("<128Q", raw))

    for t in range(t_cost):
        for part in range(4):
            for lane in range(lanes):
                independent = t == 0 and part < 2
                row = memory[lane]
                addresses = None
                for i in range(segment):
                    if independent and (addresses is None or i % 128 == 0):
                        counter = [t, lane, part, total, t_cost, 2, i // 128 + 1]
                        first = compress(zero, counter + [0] * 121)
                        addresses = compress(zero, first)
                    if t == 0 and part == 0 and i < 2:
                        continue
                    col = part * segment + i
                    previous = row[col - 1]
                    word = addresses[i % 128] if independent else previous[0]
                    j1, j2 = word & M32, word >> 32

                    ref_lane = lane if t == 0 and part == 0 else j2 % lanes
                    finished = part * segment if t == 0 else columns - segment
                    if ref_lane == lane:
                        window = finished + i - 1
                    else:
                        window = finished - (1 if i == 0 else 0)
                    back = (window * ((j1 * j1) >> 32)) >> 32
                    start = 0 if t == 0 else ((part + 1) % 4) * segment
                    ref_col = (start + window - 1 - back) % columns

                    block = compress(previous, memory[ref_lane][ref_col])
                    if t > 0:
                        block = [a ^ b for a, b in zip(block, row[col])]
                    row[col] = block

    last = memory[0][-1]
    for lane in range(1, lanes):
        last = [a ^ b for a, b in zip(last, memory[lane][-1])]
    return variable_hash(struct.pack("<128Q", *last), size)


# ------------------------------------------------------- XChaCha20-Poly1305


def chacha_rounds(state):
    x = state[:]

    def quarter(a, b, c, d):
        x[a] = (x[a] + x[b]) & M32
        x[d] ^= x[a]
        x[d] = ((x[d] << 16) | (x[d] >> 16)) & M32
        x[c] = (x[c] + x[d]) & M32
        x[b] ^= x[c]
        x[b] = ((x[b] << 12) | (x[b] >> 20)) & M32
        x[a] = (x[a] + x[b]) & M32
        x[d] ^= x[a]
        x[d] = ((x[d] << 8) | (x[d] >> 24)) & M32
        x[c] = (x[c] + x[d]) & M32
        x[b] ^= x[c]
        x[b] = ((x[b] << 7) | (x[b] >> 25)) & M32

    for _ in range(10):
        quarter(0, 4, 8, 12)
        quarter(1, 5, 9, 13)
        quarter(2, 6, 10, 14)
        quarter(3, 7, 11, 15)
        quarter(0, 5, 10, 15)
        quarter(1, 6, 11, 12)
        quarter(2, 7, 8, 13)
        quarter(3, 4, 9, 14)
    return x


def chacha_state(key, tail):
    words = struct.unpack("<4I", b"expand 32-byte k")
    return list(words + struct.unpack("<8I", key) + struct.unpack("<4I", tail))


def hchacha20(key, nonce16):
    x = chacha_rounds(chacha_state(key, nonce16))
    return struct.pack("<8I", *x[:4], *x[12:])


def chacha20(key, nonce12, counter, data):
    out = bytearray()
    for offset in range(0, len(data), 64):
        state = chacha_state(key, le32(counter + offset // 64) + nonce12)
        words = [(a + b) & M32 for a, b in zip(chacha_rounds(state), state)]
        stream = struct.pack("<16I", *words)
        out += bytes(a ^ b for a, b in zip(data[offset : offset + 64], stream))
    return bytes(out)


def poly1305(key, message):
    r = int.from_bytes(key[:16], "little") & 0x0FFFFFFC0FFFFFFC0FFFFFFC0FFFFFFF
    acc = 0
    for offset in range(0, len(message), 16):
        block = message[offset : offset + 16] + b"\x01"
        acc = (acc + int.from_bytes(block, "little")) * r % (2**130 - 5)
    tag = (acc + int.from_bytes(key[16:], "little")) & (2**128 - 1)
    return tag.to_bytes(16, "little")


def xchacha20poly1305(key, nonce24, aad, plaintext):
    subkey = hchacha20(key, nonce24[:16])
    nonce = bytes(4) + nonce24[16:]
    ciphertext = chacha20(subkey, nonce, 1, plaintext)

    def padded(data):
        return data + bytes(-len(data) % 16)

    lengths = struct.pack("<QQ", len(aad), len(ciphertext))
    one_time = chacha20(subkey, nonce, 0, bytes(32))
    tag = poly1305(one_time, padded(aad) + padded(ciphertext) + lengths)
    return ciphertext + tag


# ------------------------------------------------------------ the envelope


def backup_file(password, salt, nonce, m_cost, t_cost, p_cost, plaintext):
    """The layout documented at the top of crates/mfa-core/src/container.rs."""
    header = json.dumps(
        {
            "cipher": "xchacha20poly1305",
            "nonce": base64.b64encode(nonce).decode(),
            "kdf": {
                "id": "argon2id",
                "m_cost": m_cost,
                "t_cost": t_cost,
                "p_cost": p_cost,
                "salt": base64.b64encode(salt).decode(),
            },
        },
        separators=(",", ":"),
    ).encode()
    aad = b"MFABACKP" + b"\x01" + struct.pack("<H", len(header)) + header
    key = argon2id(password, salt, m_cost, t_cost, p_cost, 32)
    return aad + xchacha20poly1305(key, nonce, aad, plaintext)


# --------------------------------------------------------------- self-test


def self_test():
    # RFC 9106 section 5.3.
    tag = argon2id(
        b"\x01" * 32, b"\x02" * 16, 32, 3, 4, 32, b"\x03" * 8, b"\x04" * 12
    )
    assert tag.hex() == (
        "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659"
    ), tag.hex()

    # draft-irtf-cfrg-xchacha-03 appendix A.3.1.
    sealed = xchacha20poly1305(
        bytes(range(0x80, 0xA0)),
        bytes(range(0x40, 0x58)),
        bytes.fromhex("50515253c0c1c2c3c4c5c6c7"),
        b"Ladies and Gentlemen of the class of '99: If I could offer you "
        b"only one tip for the future, sunscreen would be it.",
    )
    assert sealed[:16].hex() == "bd6d179d3e83d43b9576579493c0e939", sealed.hex()
    assert sealed[-16:].hex() == "c0875924c1c7987947deafd8780acf49", sealed.hex()


def main():
    self_test()
    if "--check" in sys.argv[1:]:
        print("ok: RFC 9106 and draft-irtf-cfrg-xchacha-03 vectors reproduced")
        return

    sealed = backup_file(
        password=b"correct horse battery staple",
        salt=bytes(range(16)),
        nonce=bytes(range(24)),
        # Two passes and two lanes, so the fixture reaches the parts of
        # Argon2id that a single pass over a single lane never does.
        m_cost=8 * 1024,
        t_cost=2,
        p_cost=2,
        plaintext=b"written by tools/container_ref.py",
    )
    text = base64.b64encode(sealed).decode()
    print("const REFERENCE_FILE: &str = concat!(")
    for offset in range(0, len(text), 72):
        print(f'    "{text[offset : offset + 72]}",')
    print(");")


if __name__ == "__main__":
    main()
