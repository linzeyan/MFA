"""Independent WebAuthn passkey reference: P-256, CBOR and ECDSA from scratch.

Shares no code with `mfa-core` and imports nothing outside the Python standard
library, which is the whole point: a COSE key or an authenticator-data blob
produced by the implementation under test proves nothing about either.

Everything here is written from the published specs:

  * SEC 1 / FIPS 186-4   -- the P-256 curve, point arithmetic, DER signatures
  * RFC 6979             -- deterministic ECDSA, so a signature is a fixture
  * RFC 8949 §3          -- CBOR, in CTAP2 canonical form
  * WebAuthn Level 3 §6  -- authenticator data, attestation object, COSE_Key

Deterministic nonces are what make this usable as a known-answer test: with
RFC 6979 there is exactly one correct signature for a given key and message,
so the Rust test can compare bytes rather than merely verify. The `--check`
mode proves the ECDSA here is right before anything is generated from it, by
reproducing RFC 6979's own P-256/SHA-256 vectors.

Usage:
    python3 -I tools/passkey_ref.py --check   # self-test against RFC 6979
    python3 -I tools/passkey_ref.py           # print the Rust fixtures
"""

import hashlib
import hmac
import sys

# ---------------------------------------------------------------- the curve

# NIST P-256, a.k.a. secp256r1 / prime256v1 (FIPS 186-4 D.1.2.3).
P = 0xFFFFFFFF00000001000000000000000000000000FFFFFFFFFFFFFFFFFFFFFFFF
A = P - 3
B = 0x5AC635D8AA3A93E7B3EBBD55769886BC651D06B0CC53B0F63BCE3C3E27D2604B
N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551
GX = 0x6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296
GY = 0x4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5

G = (GX, GY)


def point_add(p, q):
    """Affine addition on y^2 = x^3 + ax + b, with None as the identity."""
    if p is None:
        return q
    if q is None:
        return p
    x1, y1 = p
    x2, y2 = q
    if x1 == x2:
        if (y1 + y2) % P == 0:
            return None
        # Doubling: the tangent's slope.
        lam = (3 * x1 * x1 + A) * pow(2 * y1, -1, P) % P
    else:
        lam = (y2 - y1) * pow(x2 - x1, -1, P) % P
    x3 = (lam * lam - x1 - x2) % P
    return (x3, (lam * (x1 - x3) - y1) % P)


def scalar_mul(k, p):
    """Double-and-add. Not constant time, and does not need to be: this runs
    on fixtures in a repository, never on a user's key."""
    result = None
    addend = p
    while k:
        if k & 1:
            result = point_add(result, addend)
        addend = point_add(addend, addend)
        k >>= 1
    return result


def on_curve(p):
    x, y = p
    return (y * y - x * x * x - A * x - B) % P == 0


# ------------------------------------------------- RFC 6979 deterministic k

QLEN = N.bit_length()  # 256
RLEN = (QLEN + 7) // 8  # 32


def bits2int(data):
    """RFC 6979 §2.3.2: take the leftmost qlen bits."""
    value = int.from_bytes(data, "big")
    excess = len(data) * 8 - QLEN
    return value >> excess if excess > 0 else value


def int2octets(value):
    """RFC 6979 §2.3.3: fixed rlen octets, so 32 even for a small scalar."""
    return value.to_bytes(RLEN, "big")


def bits2octets(data):
    """RFC 6979 §2.3.4."""
    z1 = bits2int(data)
    z2 = z1 - N
    return int2octets(z1 if z2 < 0 else z2)


def generate_k(private, digest):
    """RFC 6979 §3.2, the HMAC_DRBG that replaces a random nonce."""
    hlen = hashlib.sha256().digest_size
    v = b"\x01" * hlen
    k = b"\x00" * hlen
    seed = int2octets(private) + bits2octets(digest)

    def mac(key, data):
        return hmac.new(key, data, hashlib.sha256).digest()

    k = mac(k, v + b"\x00" + seed)
    v = mac(k, v)
    k = mac(k, v + b"\x01" + seed)
    v = mac(k, v)

    while True:
        t = b""
        while len(t) * 8 < QLEN:
            v = mac(k, v)
            t += v
        candidate = bits2int(t)
        if 1 <= candidate < N:
            return candidate
        k = mac(k, v + b"\x00")
        v = mac(k, v)


def sign(private, message):
    """ECDSA over SHA-256, returning (r, s) with the RFC 6979 nonce."""
    digest = hashlib.sha256(message).digest()
    e = bits2int(digest)
    while True:
        k = generate_k(private, digest)
        point = scalar_mul(k, G)
        r = point[0] % N
        if r == 0:
            continue
        s = pow(k, -1, N) * (e + r * private) % N
        if s != 0:
            return r, s


def verify(public, message, r, s):
    """Only here to catch a signer that is self-consistently wrong."""
    if not (1 <= r < N and 1 <= s < N):
        return False
    e = bits2int(hashlib.sha256(message).digest())
    w = pow(s, -1, N)
    point = point_add(scalar_mul(e * w % N, G), scalar_mul(r * w % N, public))
    return point is not None and point[0] % N == r


# --------------------------------------------------------- DER, for ES256

def der_integer(value):
    """An ASN.1 INTEGER: minimal length, and a leading zero whenever the top
    bit is set, because DER INTEGERs are signed and these numbers are not."""
    raw = value.to_bytes((value.bit_length() + 7) // 8 or 1, "big")
    if raw[0] & 0x80:
        raw = b"\x00" + raw
    return bytes([0x02, len(raw)]) + raw


def der_signature(r, s):
    """SEQUENCE { r INTEGER, s INTEGER } -- what ES256 means in WebAuthn.

    The sequence is always short enough for a single length byte (72 bytes at
    the very most), so no long-form length is needed.
    """
    body = der_integer(r) + der_integer(s)
    assert len(body) < 128
    return bytes([0x30, len(body)]) + body


# ------------------------------------------------------------------- CBOR

def cbor_head(major, value):
    """RFC 8949 §3, shortest form, which is what canonical CBOR requires."""
    if value < 24:
        return bytes([major << 5 | value])
    if value < 0x100:
        return bytes([major << 5 | 24, value])
    if value < 0x10000:
        return bytes([major << 5 | 25]) + value.to_bytes(2, "big")
    if value < 0x100000000:
        return bytes([major << 5 | 26]) + value.to_bytes(4, "big")
    return bytes([major << 5 | 27]) + value.to_bytes(8, "big")


def cbor_uint(value):
    return cbor_head(0, value)


def cbor_nint(value):
    """A negative integer. `value` is the number itself, so -7 -> nint(-7)."""
    return cbor_head(1, -1 - value)


def cbor_bytes(value):
    return cbor_head(2, len(value)) + value


def cbor_text(value):
    raw = value.encode()
    return cbor_head(3, len(raw)) + raw


def cbor_map(pairs):
    """CTAP2 canonical CBOR: keys sorted by their encoded bytes, shortest
    form, definite length. Sorting here rather than trusting the caller is
    the only independence that matters -- if `mfa-core` writes its keys in
    the wrong order, this disagrees with it."""
    encoded = sorted((key, value) for key, value in pairs)
    out = cbor_head(5, len(encoded))
    for key, value in encoded:
        out += key + value
    return out


# -------------------------------------------------------------- WebAuthn

AAGUID = bytes.fromhex("ee65c42494014ebbb7ae0ca281578397")

FLAG_UP = 0x01
FLAG_UV = 0x04
FLAG_BE = 0x08
FLAG_BS = 0x10
FLAG_AT = 0x40


def cose_key(public):
    """A COSE_Key for an ES256 public key (RFC 8152 §13.1.1, WebAuthn §6.5.1.1).

    kty=2 (EC2), alg=-7 (ES256), crv=1 (P-256), then the uncompressed
    coordinates, each padded to the field size -- a 31-byte x is a real
    possibility about one time in 256 and a classic source of a key that is
    right everywhere except in the one fixture nobody regenerated.
    """
    x, y = public
    return cbor_map([
        (cbor_uint(1), cbor_uint(2)),
        (cbor_uint(3), cbor_nint(-7)),
        (cbor_nint(-1), cbor_uint(1)),
        (cbor_nint(-2), cbor_bytes(x.to_bytes(32, "big"))),
        (cbor_nint(-3), cbor_bytes(y.to_bytes(32, "big"))),
    ])


def authenticator_data(rp_id, credential_id, public, user_verified, attested):
    """WebAuthn §6.1: rpIdHash || flags || signCount [|| attestedCredentialData].

    signCount is zero: a synced credential cannot have a counter that both
    increases on every use and agrees across devices, and WebAuthn §6.1.1
    permits zero to mean "no counter".
    """
    flags = FLAG_UP | FLAG_BE | FLAG_BS
    if user_verified:
        flags |= FLAG_UV
    if attested:
        flags |= FLAG_AT

    out = hashlib.sha256(rp_id.encode()).digest()
    out += bytes([flags])
    out += (0).to_bytes(4, "big")
    if attested:
        out += AAGUID
        out += len(credential_id).to_bytes(2, "big")
        out += credential_id
        out += cose_key(public)
    return out


def attestation_object(auth_data):
    """WebAuthn §6.5.4 with attestation format `none`."""
    return cbor_map([
        (cbor_text("fmt"), cbor_text("none")),
        (cbor_text("attStmt"), cbor_map([])),
        (cbor_text("authData"), cbor_bytes(auth_data)),
    ])


# ------------------------------------------------------------- self-test

def check():
    """RFC 6979 A.2.5: P-256 with SHA-256, the published k, r and s.

    If this fails, nothing else in this file is worth reading, which is why
    it runs before the fixtures are printed and not as a separate courtesy.
    """
    private = 0xC9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721
    public = (
        0x60FED4BA255A9D31C961EB74C6356D68C049B8923B61FA6CE669622E60F29FB6,
        0x7903FE1008B8BC99A41AE9E95628BC64F2F1B20C2D7E9F5177A3C294D4462299,
    )
    assert scalar_mul(private, G) == public, "public key does not match RFC 6979"
    assert on_curve(public)

    vectors = [
        (
            b"sample",
            0xA6E3C57DD01ABE90086538398355DD4C3B17AA873382B0F24D6129493D8AAD60,
            0xEFD48B2AACB6A8FD1140DD9CD45E81D69D2C877B56AAF991C34D0EA84EAF3716,
            0xF7CB1C942D657C41D436C7A1B6E29F65F3E900DBB9AFF4064DC4AB2F843ACDA8,
        ),
        (
            b"test",
            0xD16B6AE827F17175E040871A1C7EC3500192C4C92677336EC2537ACAEE0008E0,
            0xF1ABB023518351CD71D881567B1EA663ED3EFCF6C5132B354F28D3B0B7D38367,
            0x019F4113742A2B14BD25926B49C649155F267E60D3814B4C0CC84250E46F0083,
        ),
    ]
    for message, want_k, want_r, want_s in vectors:
        digest = hashlib.sha256(message).digest()
        got_k = generate_k(private, digest)
        assert got_k == want_k, f"k wrong for {message!r}"
        got_r, got_s = sign(private, message)
        assert (got_r, got_s) == (want_r, want_s), f"signature wrong for {message!r}"
        assert verify(public, message, got_r, got_s)

    # RFC 8949's own examples, for the CBOR half.
    assert cbor_uint(0) == b"\x00"
    assert cbor_uint(23) == b"\x17"
    assert cbor_uint(24) == b"\x18\x18"
    assert cbor_uint(1000) == bytes.fromhex("1903e8")
    assert cbor_nint(-1) == b"\x20"
    assert cbor_nint(-7) == b"\x26"
    assert cbor_text("a") == b"\x61\x61"
    assert cbor_bytes(b"\x01\x02\x03\x04") == bytes.fromhex("4401020304")
    assert cbor_map([]) == b"\xa0"
    assert cbor_map([(cbor_uint(1), cbor_uint(2)), (cbor_uint(3), cbor_uint(4))]) == \
        bytes.fromhex("a2010203 04".replace(" ", ""))

    print("RFC 6979 A.2.5 and RFC 8949 §3: all vectors reproduced")


# -------------------------------------------------------------- fixtures

# Derived from a phrase rather than typed out, so that regenerating these is
# a matter of running the script and not of trusting a paste.
PRIVATE = int.from_bytes(hashlib.sha256(b"MFA passkey reference key").digest(), "big")
CREDENTIAL_ID = hashlib.sha256(b"MFA passkey reference credential").digest()
USER_HANDLE = hashlib.sha256(b"MFA passkey reference user").digest()[:16]
RP_ID = "example.com"
# Opaque to an authenticator: the platform builds the client data, hashes it
# and hands us only this. Any 32 bytes exercise the same code path.
CLIENT_DATA_HASH = hashlib.sha256(b'{"type":"webauthn.get","challenge":"ref"}').digest()


def fixtures():
    assert 1 <= PRIVATE < N, "derived scalar is out of range; change the phrase"
    public = scalar_mul(PRIVATE, G)
    assert on_curve(public)

    reg_auth = authenticator_data(RP_ID, CREDENTIAL_ID, public, True, True)
    att_obj = attestation_object(reg_auth)

    lines = []
    lines.append("// Generated by `python3 -I tools/passkey_ref.py`, which implements")
    lines.append("// P-256, RFC 6979, CBOR and WebAuthn from the specs and shares no code")
    lines.append("// with mfa-core. Regenerate rather than edit.")
    lines.append("")
    lines.append(f'const PRIVATE_KEY: &str = "{PRIVATE.to_bytes(32, "big").hex()}";')
    lines.append(f'const CREDENTIAL_ID: &str = "{CREDENTIAL_ID.hex()}";')
    lines.append(f'const USER_HANDLE: &str = "{USER_HANDLE.hex()}";')
    lines.append(f'const RP_ID: &str = "{RP_ID}";')
    lines.append(f'const CLIENT_DATA_HASH: &str = "{CLIENT_DATA_HASH.hex()}";')
    lines.append("")
    lines.append(f'const COSE_KEY: &str = "{cose_key(public).hex()}";')
    lines.append(f'const REGISTRATION_AUTH_DATA: &str = "{reg_auth.hex()}";')
    lines.append(f'const ATTESTATION_OBJECT: &str = "{att_obj.hex()}";')

    for verified in (True, False):
        auth = authenticator_data(RP_ID, CREDENTIAL_ID, public, verified, False)
        r, s = sign(PRIVATE, auth + CLIENT_DATA_HASH)
        assert verify(public, auth + CLIENT_DATA_HASH, r, s)
        suffix = "VERIFIED" if verified else "UNVERIFIED"
        lines.append("")
        lines.append(f'const ASSERTION_AUTH_DATA_{suffix}: &str = "{auth.hex()}";')
        lines.append(f'const ASSERTION_SIGNATURE_{suffix}: &str = "{der_signature(r, s).hex()}";')
        # Low-S is not a P-256 rule, but some libraries normalise anyway. If
        # the Rust side ever disagrees only in `s`, this is the first thing
        # to check: n - s is the other valid encoding of the same signature.
        if s > N // 2:
            lines.append(f"// note: s is above n/2; the low-S form would be "
                         f"{der_signature(r, N - s).hex()}")

    print("\n".join(lines))


if __name__ == "__main__":
    if "--check" in sys.argv:
        check()
    else:
        check()
        print()
        fixtures()
