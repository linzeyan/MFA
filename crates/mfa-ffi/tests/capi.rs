//! The JSON command bus, including the pointer path a C caller takes.

use std::ffi::{CStr, CString};

use mfa_ffi::capi::{dispatch_text, mfa_call, mfa_string_free};
use serde_json::{json, Value};

const T0: i64 = 1_700_000_000_000;
const URI: &str = "otpauth://totp/Example:alice@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example";

/// Sends a request and returns the parsed response.
fn call(request: Value) -> Value {
    serde_json::from_str(&dispatch_text(&request.to_string())).expect("a JSON response")
}

/// Sends a request and unwraps `ok`, panicking on an error response.
fn ok(request: Value) -> Value {
    let response = call(request);
    response
        .get("ok")
        .cloned()
        .unwrap_or_else(|| panic!("expected ok, got {response}"))
}

/// Sends a request and returns the error's `kind`.
fn error_kind(request: Value) -> String {
    let response = call(request);
    response["error"]["kind"]
        .as_str()
        .unwrap_or_else(|| panic!("expected an error, got {response}"))
        .to_owned()
}

/// A fresh vault, returning its handle and data key.
fn open_vault() -> (u64, Value) {
    let key = ok(json!({"method": "generate_data_key"}));
    let opened = ok(json!({"method": "create", "params": {"data_key": key}}));
    (opened["handle"].as_u64().expect("a handle"), key)
}

#[test]
fn a_whole_session_goes_through_json() {
    let (handle, key) = open_vault();

    let id = ok(json!({
        "method": "add_uri", "handle": handle,
        "params": {"uri": URI, "now_ms": T0}
    }));

    let accounts = ok(json!({
        "method": "accounts", "handle": handle,
        "params": {"now_secs": 59}
    }));
    assert_eq!(accounts.as_array().unwrap().len(), 1);
    assert_eq!(accounts[0]["id"], id);
    assert_eq!(accounts[0]["display_name"], "Example (alice@example.com)");
    // Cross-checked against Python's hmac (tools/totp_ref.py).
    assert_eq!(accounts[0]["code"], "996554");
    assert_eq!(accounts[0]["remaining_secs"], 1);

    // Seal, reopen, and the account is still there.
    let file = ok(json!({"method": "seal", "handle": handle}));
    let reopened = ok(json!({"method": "open", "params": {"data_key": key, "file": file}}));
    let second = reopened["handle"].as_u64().unwrap();

    let again = ok(json!({
        "method": "accounts", "handle": second,
        "params": {"now_secs": 59}
    }));
    assert_eq!(again, accounts);
}

/// The Windows shell edits an account's parameters through this bus too.
#[test]
fn set_totp_goes_through_json_and_refuses_bad_values() {
    let (handle, _) = open_vault();
    let id = ok(json!({
        "method": "add_uri", "handle": handle,
        "params": {"uri": URI, "now_ms": T0}
    }));

    ok(json!({
        "method": "set_totp", "handle": handle,
        "params": {"id": id, "algorithm": "SHA512", "digits": 8, "period": 60, "now_ms": T0 + 1}
    }));
    let account = &ok(json!({
        "method": "accounts", "handle": handle,
        "params": {"now_secs": 59}
    }))[0];
    assert_eq!(
        (
            &account["algorithm"],
            &account["digits"],
            &account["period"]
        ),
        (&json!("SHA512"), &json!(8), &json!(60))
    );

    assert_eq!(
        error_kind(json!({
            "method": "set_totp", "handle": handle,
            "params": {"id": id, "algorithm": "SHA1", "digits": 12, "period": 30, "now_ms": T0 + 2}
        })),
        "BadAccount"
    );
}

#[test]
fn a_handle_can_be_closed_and_is_then_refused() {
    let (handle, _) = open_vault();
    assert_eq!(ok(json!({"method": "count", "handle": handle})), 0);

    assert_eq!(ok(json!({"method": "close", "handle": handle})), true);
    // Closing twice says so rather than failing.
    assert_eq!(ok(json!({"method": "close", "handle": handle})), false);

    // And the handle is no longer usable, with a message that says what to do.
    let response = call(json!({"method": "count", "handle": handle}));
    assert_eq!(response["error"]["kind"], "NotFound");
    assert!(response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("not open"));
}

#[test]
fn a_bad_request_is_an_error_rather_than_a_crash() {
    // Not JSON at all.
    let response: Value = serde_json::from_str(&dispatch_text("}{")).unwrap();
    assert!(response.get("error").is_some());

    // No such method.
    assert_eq!(error_kind(json!({"method": "fly"})), "Other");

    // A method that needs a handle, without one.
    assert_eq!(error_kind(json!({"method": "count"})), "Other");

    // Right method, wrong parameters.
    let (handle, _) = open_vault();
    assert_eq!(
        error_kind(json!({"method": "accounts", "handle": handle, "params": {}})),
        "Other"
    );
    assert_eq!(
        error_kind(json!({
            "method": "accounts", "handle": handle,
            "params": {"now_secs": "half past three"}
        })),
        "Other"
    );

    // A handle that was never issued.
    assert_eq!(
        error_kind(json!({"method": "count", "handle": 999_999})),
        "NotFound"
    );
}

#[test]
fn failures_carry_a_kind_the_caller_can_branch_on() {
    let (handle, _) = open_vault();
    ok(json!({"method": "add_uri", "handle": handle, "params": {"uri": URI, "now_ms": T0}}));

    let backup = ok(json!({
        "method": "export_backup", "handle": handle,
        "params": {"password": "correct horse battery"}
    }));

    assert_eq!(
        error_kind(json!({
            "method": "import_backup", "handle": handle,
            "params": {"file": backup, "password": "wrong"}
        })),
        "WrongPassword"
    );
    assert_eq!(
        error_kind(json!({"method": "preview_uri", "params": {"uri": "https://example.com"}})),
        "BadUri"
    );
    assert_eq!(
        error_kind(json!({
            "method": "open",
            "params": {"data_key": vec![0u8; 32], "file": vec![0u8; 64]}
        })),
        "BadFile"
    );
}

#[test]
fn the_settings_and_sync_surface_is_reachable() {
    let (handle, _) = open_vault();

    assert_eq!(
        ok(json!({"method": "lock_config", "handle": handle}))["background_timeout_secs"],
        30
    );
    ok(json!({
        "method": "set_lock_config", "handle": handle,
        "params": {"config": {"biometric_enabled": false, "background_timeout_secs": 120},
                   "now_ms": T0}
    }));
    assert_eq!(
        ok(json!({"method": "lock_config", "handle": handle}))["background_timeout_secs"],
        120
    );

    let target_id = ok(json!({
        "method": "upsert_sync_target", "handle": handle,
        "params": {"target": {
            "id": "", "kind": "Server", "label": "home",
            "location": "https://mfa.example.com", "enabled": true
        }, "now_ms": T0}
    }));
    let targets = ok(json!({"method": "sync_targets", "handle": handle}));
    assert_eq!(targets.as_array().unwrap().len(), 1);
    assert_eq!(targets[0]["id"], target_id);
    assert_eq!(targets[0]["kind"], "Server");

    // One sync round, with the target still empty.
    let sync_key = ok(json!({"method": "new_sync_key"}));
    let round = ok(json!({
        "method": "sync", "handle": handle,
        "params": {
            "remotes": [{"target": target_id, "bytes": null}],
            "sync_key": sync_key
        }
    }));
    assert_eq!(round["uploads"].as_array().unwrap().len(), 1);
    assert_eq!(round["uploads"][0]["target"], target_id);
    assert!(round["failures"].as_array().unwrap().is_empty());
}

#[test]
fn the_c_entry_point_works_through_pointers() {
    // What a C# `DllImport` actually does.
    let request = CString::new(r#"{"method":"library_version"}"#).unwrap();

    let response = unsafe { mfa_call(request.as_ptr()) };
    assert!(!response.is_null());

    let text = unsafe { CStr::from_ptr(response) }
        .to_str()
        .expect("UTF-8")
        .to_owned();
    unsafe { mfa_string_free(response) };

    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert!(parsed["ok"]
        .as_str()
        .is_some_and(|version| !version.is_empty()));

    // A null request is answered, not crashed on.
    let response = unsafe { mfa_call(core::ptr::null()) };
    let text = unsafe { CStr::from_ptr(response) }
        .to_str()
        .unwrap()
        .to_owned();
    unsafe { mfa_string_free(response) };
    assert!(serde_json::from_str::<Value>(&text).unwrap()["error"].is_object());

    // Freeing null is a no-op rather than a crash.
    unsafe { mfa_string_free(core::ptr::null_mut()) };
}

#[test]
fn byte_arrays_travel_as_base64() {
    // Base64 is what a C# `byte[]` serialises to, so the far side needs no
    // converter. Pinned here because it is a wire contract: changing it
    // silently would break a client we cannot see.
    let key = ok(json!({"method": "generate_data_key"}));
    let encoded = key.as_str().expect("a Base64 string, not an array");
    use base64::Engine as _;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("valid Base64");
    assert_eq!(decoded.len(), 32);

    // And it round-trips: the string we were handed is accepted straight back.
    let opened = ok(json!({"method": "create", "params": {"data_key": key}}));
    let handle = opened["handle"].as_u64().unwrap();

    let sealed = ok(json!({"method": "seal", "handle": handle}));
    assert!(
        sealed.as_str().is_some(),
        "a sealed vault comes back as Base64"
    );
    ok(json!({"method": "open", "params": {"data_key": key, "file": sealed}}));
}

#[test]
fn a_number_array_is_still_accepted() {
    // A hand-written client that sends the obvious thing should work, even
    // though we emit Base64.
    let key: Vec<u8> = (0..32u8).collect();
    let opened = ok(json!({"method": "create", "params": {"data_key": key}}));
    assert!(opened["handle"].as_u64().is_some());

    // And a value that is not a byte is refused rather than truncated.
    let bad: Vec<u16> = vec![300; 32];
    assert_eq!(
        error_kind(json!({"method": "create", "params": {"data_key": bad}})),
        "Other"
    );
}

#[test]
fn the_passkey_surface_is_reachable_over_json() {
    // This is the whole of what a Windows plugin authenticator would do, and
    // the bytes are the point: everything a relying party sees travels as
    // Base64 in both directions. What the bytes *mean* is pinned against an
    // independent reference in `mfa-core/tests/passkey.rs`; here the question
    // is only whether the bus carries them.
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;

    let (handle, _) = open_vault();
    assert_eq!(ok(json!({"method": "passkey_count", "handle": handle})), 0);

    // Its own key on the bus too, and generated through the bus rather than
    // conjured here: a C# caller has no other way to get one.
    let credential_key = ok(json!({"method": "generate_credential_key"}))
        .as_str()
        .expect("Base64 out")
        .to_owned();

    let registration = ok(json!({
        "method": "create_passkey", "handle": handle,
        "params": {
            "request": {
                "rp_id": "example.com",
                "rp_name": "Example",
                "user_handle": b64.encode([7u8; 16]),
                "user_name": "ada@example.com",
                "user_display_name": "Ada"
            },
            "credential_key": credential_key,
            "user_verified": true,
            "now_ms": T0
        }
    }));
    let credential_id = registration["credential_id"]
        .as_str()
        .expect("Base64 out")
        .to_owned();
    for field in [
        "attestation_object",
        "authenticator_data",
        "public_key_cose",
    ] {
        let bytes = b64
            .decode(registration[field].as_str().expect("Base64 out"))
            .expect("valid Base64");
        assert!(!bytes.is_empty(), "{field} came back empty");
    }

    let listed = ok(json!({"method": "passkeys", "handle": handle}));
    assert_eq!(listed[0]["rp_id"], "example.com");
    assert_eq!(listed[0]["display_name"], "example.com (ada@example.com)");
    assert_eq!(listed[0]["credential_id"], credential_id.as_str());
    // The private key is not part of this surface and must never appear in it.
    assert!(
        !listed.to_string().contains("\"key\""),
        "the listing leaked a key field"
    );
    assert_eq!(
        ok(json!({"method": "passkeys_for", "handle": handle, "params": {"rp_id": "example.com"}}))
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert!(ok(
        json!({"method": "passkeys_for", "handle": handle, "params": {"rp_id": "other.example"}})
    )
    .as_array()
    .is_some_and(|list| list.is_empty()));

    let assertion = ok(json!({
        "method": "sign_passkey", "handle": handle,
        "params": {
            "credential_id": credential_id,
            "credential_key": credential_key,
            "client_data_hash": b64.encode([0x11u8; 32]),
            "user_verified": true
        }
    }));
    let auth_data = b64
        .decode(assertion["authenticator_data"].as_str().expect("Base64"))
        .expect("valid Base64");
    // rpIdHash || flags || signCount, and nothing else: an assertion carries
    // no attested credential data.
    assert_eq!(auth_data.len(), 37);
    assert_eq!(auth_data[32] & 0x18, 0x18, "BE and BS should both be set");
    assert_eq!(&auth_data[33..37], &[0, 0, 0, 0], "signCount is not zero");

    let signature = b64
        .decode(assertion["signature"].as_str().expect("Base64"))
        .expect("valid Base64");
    assert_eq!(signature[0], 0x30, "an ES256 signature is a DER SEQUENCE");

    // A hash of the wrong length is the shell's bug, and has to be an error
    // rather than something signed over the wrong bytes.
    assert_eq!(
        error_kind(json!({
            "method": "sign_passkey", "handle": handle,
            "params": {
                "credential_id": credential_id,
                "credential_key": credential_key,
                "client_data_hash": b64.encode([0x11u8; 20]),
                "user_verified": true
            }
        })),
        "BadAccount"
    );
    assert_eq!(
        error_kind(json!({
            "method": "sign_passkey", "handle": handle,
            "params": {
                "credential_id": b64.encode([0u8; 32]),
                "credential_key": credential_key,
                "client_data_hash": b64.encode([0x11u8; 32]),
                "user_verified": true
            }
        })),
        "NotFound"
    );

    let id = listed[0]["id"].as_str().expect("a record id");
    ok(json!({"method": "delete_passkey", "handle": handle, "params": {"id": id, "now_ms": T0}}));
    assert_eq!(ok(json!({"method": "passkey_count", "handle": handle})), 0);
    assert_eq!(
        error_kind(
            json!({"method": "delete_passkey", "handle": handle, "params": {"id": id, "now_ms": T0}})
        ),
        "NotFound"
    );
}

#[test]
fn a_sync_round_carries_bytes_both_ways_as_base64() {
    let (handle, _) = open_vault();
    ok(json!({"method": "add_uri", "handle": handle, "params": {"uri": URI, "now_ms": T0}}));
    let sync_key = ok(json!({"method": "new_sync_key"}));
    let target = "6ba7b810-9dad-11d1-80b4-00c04fd430c8";

    // An empty target: nothing to send in, one upload back.
    let round = ok(json!({
        "method": "sync", "handle": handle,
        "params": {
            "remotes": [{"target": target, "bytes": null}],
            "sync_key": sync_key
        }
    }));
    let uploaded = round["uploads"][0]["bytes"].as_str().expect("Base64 out");

    // Hand that same string back as the remote file: it should be understood,
    // and leave nothing more to do.
    let (second, _) = open_vault();
    let round = ok(json!({
        "method": "sync", "handle": second,
        "params": {
            "remotes": [{"target": target, "bytes": uploaded}],
            "sync_key": sync_key
        }
    }));
    assert_eq!(round["summary"]["added"], 1);
}

/// The Windows shell manages groups through this bus.
#[test]
fn groups_go_through_json() {
    let (handle, _) = open_vault();
    let group = ok(json!({
        "method": "add_group", "handle": handle,
        "params": {"name": "Work", "now_ms": T0}
    }));
    let id = ok(json!({
        "method": "add_uri", "handle": handle,
        "params": {"uri": URI, "group_id": group, "now_ms": T0}
    }));
    ok(json!({
        "method": "set_group_sort", "handle": handle,
        "params": {"id": group, "sort": "IssuerAsc", "now_ms": T0 + 1}
    }));
    ok(json!({
        "method": "reorder", "handle": handle,
        "params": {"group_id": group, "ids": [id], "now_ms": T0 + 2}
    }));
    ok(json!({
        "method": "reorder_groups", "handle": handle,
        "params": {"ids": [group], "now_ms": T0 + 3}
    }));

    let groups = ok(json!({"method": "groups", "handle": handle}));
    assert_eq!(
        groups,
        json!([{"id": group, "name": "Work", "sort": "IssuerAsc", "count": 1}])
    );
    let accounts = ok(json!({
        "method": "accounts", "handle": handle,
        "params": {"now_secs": 59}
    }));
    assert_eq!(accounts[0]["group_id"], group);

    assert_eq!(
        error_kind(json!({
            "method": "rename_group", "handle": handle,
            "params": {"id": group, "name": "  ", "now_ms": T0 + 4}
        })),
        "BadGroupName"
    );
    ok(json!({
        "method": "move_to_group", "handle": handle,
        "params": {"id": id, "group_id": null, "now_ms": T0 + 5}
    }));
    ok(json!({
        "method": "delete_group", "handle": handle,
        "params": {"id": group, "now_ms": T0 + 6}
    }));
    assert_eq!(ok(json!({"method": "groups", "handle": handle})), json!([]));
}
