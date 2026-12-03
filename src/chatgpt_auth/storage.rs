use super::{AuthFile, STORAGE_ERROR};
use std::{fs, io::Write, path::PathBuf};

fn path() -> Result<PathBuf, &'static str> {
    dirs::config_dir()
        .map(|root| root.join("Speeching").join("chatgpt-auth.bin"))
        .ok_or(STORAGE_ERROR)
}

// Hold this guard while modifying the file or rotating a refresh token.
pub(super) fn lock() -> Result<fs::File, &'static str> {
    let path = path()?.with_extension("lock");
    fs::create_dir_all(path.parent().ok_or(STORAGE_ERROR)?).map_err(|_| STORAGE_ERROR)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| STORAGE_ERROR)?;
    file.try_lock()
        .map_err(|_| "ChatGPT credentials are in use by another Speeching window.")?;
    Ok(file)
}

pub(super) fn load() -> Result<AuthFile, &'static str> {
    let bytes = match fs::read(path()?) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AuthFile::default())
        }
        Err(_) => return Err(STORAGE_ERROR),
    };
    let plaintext = protect(&bytes, false)?;
    serde_json::from_slice(&plaintext).map_err(|_| STORAGE_ERROR)
}

pub(super) fn save(value: &AuthFile) -> Result<(), &'static str> {
    let path = path()?;
    let plaintext = serde_json::to_vec(value).map_err(|_| STORAGE_ERROR)?;
    let encrypted = protect(&plaintext, true)?;
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or(STORAGE_ERROR)?)
        .map_err(|_| STORAGE_ERROR)?;
    temp.write_all(&encrypted).map_err(|_| STORAGE_ERROR)?;
    temp.as_file().sync_all().map_err(|_| STORAGE_ERROR)?;
    temp.persist(path).map_err(|_| STORAGE_ERROR)?;
    Ok(())
}

#[cfg(windows)]
fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>, &'static str> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into().map_err(|_| STORAGE_ERROR)?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // DPAPI binds the ciphertext to the current Windows user's logon credentials.
    unsafe {
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        let ok = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), flags, &mut output)
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                flags,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(STORAGE_ERROR);
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Result<Vec<u8>, &'static str> {
    Err("ChatGPT sign-in is available in the Windows app.")
}

#[cfg(all(test, windows))]
#[test]
fn protects_an_entire_token_bundle_with_windows_dpapi() {
    let input = b"synthetic credentials".repeat(300);
    let encrypted = protect(&input, true).unwrap();
    assert!(!encrypted
        .windows(21)
        .any(|part| part == b"synthetic credentials"));
    assert_eq!(protect(&encrypted, false).unwrap(), input);
}
