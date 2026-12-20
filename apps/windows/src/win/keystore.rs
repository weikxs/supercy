//! The history's key in Windows Credential Manager, as a generic credential of this user. Supercy
//! reads and writes only the entries it created itself (`Supercy/...`), never anything else.

use std::ptr::null_mut;

use cy_ffi::{Keystore, KeystoreError};
use windows_sys::Win32::Foundation::{FILETIME, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use zeroize::{Zeroize, Zeroizing};

use super::consts::{CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, ERROR_NOT_FOUND};
use crate::keystore::target_name;
use crate::text::wide;

/// Credential Manager, for this Windows user only.
#[derive(Debug, Default)]
pub struct CredentialKeystore;

fn failed(call: &str) -> KeystoreError {
    // SAFETY: no arguments; reads the calling thread's last error.
    let code = unsafe { GetLastError() };
    KeystoreError::Unavailable {
        message: format!("{call} failed with error {code}"),
    }
}

impl Keystore for CredentialKeystore {
    fn read(&self, account: String) -> Result<Option<Vec<u8>>, KeystoreError> {
        let target = wide(&target_name(&account));
        let mut credential: *mut CREDENTIALW = null_mut();
        // SAFETY: `target` is NUL-terminated; on success Windows allocates `credential`.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &raw mut credential) } == 0 {
            // SAFETY: no arguments.
            if unsafe { GetLastError() } == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(failed("CredReadW"));
        }
        // SAFETY: on success `credential` points to a valid CREDENTIALW whose blob holds
        // `CredentialBlobSize` bytes; it is freed once, after the copy.
        let secret = unsafe {
            let found = &*credential;
            let secret = if found.CredentialBlob.is_null() {
                Vec::new()
            } else {
                let size = found.CredentialBlobSize as usize;
                let copy = std::slice::from_raw_parts(found.CredentialBlob, size).to_vec();
                // Windows' copy is wiped before it is handed back.
                std::slice::from_raw_parts_mut(found.CredentialBlob, size).zeroize();
                copy
            };
            CredFree(credential.cast());
            secret
        };
        Ok(Some(secret))
    }

    fn write(&self, account: String, secret: Vec<u8>) -> Result<(), KeystoreError> {
        let mut target = wide(&target_name(&account));
        let mut user = wide("Supercy");
        let mut blob = Zeroizing::new(secret);
        let credential = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: null_mut(),
            LastWritten: FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            CredentialBlobSize: u32::try_from(blob.len()).map_err(|_| failed("CredWriteW"))?,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: null_mut(),
            TargetAlias: null_mut(),
            UserName: user.as_mut_ptr(),
        };
        // SAFETY: every pointer in `credential` points into buffers alive for the call.
        let written = unsafe { CredWriteW(&raw const credential, 0) } != 0;
        if written {
            Ok(())
        } else {
            Err(failed("CredWriteW"))
        }
    }

    fn delete(&self, account: String) -> Result<(), KeystoreError> {
        let target = wide(&target_name(&account));
        // SAFETY: `target` is NUL-terminated.
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 {
            return Ok(());
        }
        // SAFETY: no arguments.
        if unsafe { GetLastError() } == ERROR_NOT_FOUND {
            Ok(())
        } else {
            Err(failed("CredDeleteW"))
        }
    }
}
