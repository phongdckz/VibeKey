//! Update logic that needs no network and no window: versions, the signed
//! manifest, the marker file, and the file swap with its rollback.
//!
//! Trust model: the release workflow signs `update.txt` with an Ed25519 key.
//! The app checks that signature before it reads a single field, then builds
//! the download address itself from a pinned base, so nothing inside the
//! manifest can redirect the download to another host. The manifest holds the
//! SHA-256 and the size of the exe, which the downloader checks afterwards.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// After a check ends (any result), another check is refused for this long
/// (the About button is greyed out), so the button cannot hammer GitHub.
pub const CHECK_COOLDOWN: Duration = Duration::from_secs(30);

/// True while a check that ended at `finished` is still inside `CHECK_COOLDOWN`.
pub fn cooling_down(finished: Option<Instant>, now: Instant) -> bool {
    finished.is_some_and(|t| now.saturating_duration_since(t) < CHECK_COOLDOWN)
}

/// Releases page of the project. Every address below is built from it.
pub const BASE: &str = "https://github.com/phongdckz/VibeKey/releases";
/// Redirects to the newest published (not draft, not pre-release) release.
pub const MANIFEST_URL: &str = "https://github.com/phongdckz/VibeKey/releases/latest/download/update.txt";
pub const SIG_URL: &str = "https://github.com/phongdckz/VibeKey/releases/latest/download/update.txt.sig";
/// Opened in the browser when the app cannot replace itself.
pub const RELEASE_PAGE: &str = "https://github.com/phongdckz/VibeKey/releases/latest";

pub const MARKER_NAME: &str = "vibekey.update";
/// Largest exe the updater accepts (the shipped one is about 350 KB).
const MAX_EXE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 4096;
pub const SIG_BYTES: usize = 64;

/// Public keys that may sign a release. A second slot allows key rotation:
/// ship the new key in a release that the old key signed.
///
/// An all-zero slot means "not set up" and never verifies anything (fails
/// closed), so an unused rotation slot can be left as zeros.
pub const PUBLIC_KEYS: [[u8; 32]; 1] = [[
    0x2c, 0xfc, 0x97, 0x81, 0xfe, 0x12, 0x87, 0xa5, 0x2b, 0xb0, 0x6b, 0x2e, 0xd0, 0x38, 0x10, 0x07,
    0xf4, 0xc2, 0x3a, 0x59, 0xb2, 0x40, 0xdc, 0xb3, 0x37, 0x83, 0xa0, 0x73, 0x40, 0xd4, 0xcb, 0xe1,
]];

// ---------------------------------------------------------------------------
// Versions

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// `1.2.3` only: three groups of digits. Rejects `v1.2.3`, `1.2`, `1.2.3-rc1`.
    pub fn parse(s: &str) -> Option<Version> {
        let mut it = s.split('.');
        let mut next = || -> Option<u32> {
            let p = it.next()?;
            if p.is_empty() || p.len() > 9 || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            p.parse().ok()
        };
        let v = Version(next()?, next()?, next()?);
        if it.next().is_some() { None } else { Some(v) }
    }

    /// The version this program was built as.
    pub fn current() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Strictly newer. An equal or older remote version is never installed.
pub fn is_newer(remote: Version, local: Version) -> bool {
    remote > local
}

// ---------------------------------------------------------------------------
// What the UI shows

/// Why a check or an install stopped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpdateError {
    /// No connection, timeout, or an HTTP error.
    Network,
    /// The server answered, but the answer is not a valid release.
    Invalid,
    /// The manifest signature does not verify.
    Signature,
    /// The downloaded exe does not match the signed hash or size.
    Hash,
    /// The folder of the exe cannot be written, so it cannot replace itself.
    ReadOnlyFolder,
    /// Writing or renaming the files failed.
    Replace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(Manifest),
    Downloading,
    /// The new exe is in place; the app is about to restart into it.
    ReadyToRestart(Version),
    Failed(UpdateError),
    /// The named version died at start and the old exe was put back.
    RolledBack(Version),
}

impl UpdateState {
    /// A small number that changes whenever the picture the UI draws would
    /// change, so a window can cheaply notice and repaint.
    pub fn tag(&self) -> u32 {
        match self {
            UpdateState::Idle => 0,
            UpdateState::Checking => 1,
            UpdateState::UpToDate => 2,
            UpdateState::Available(m) => {
                let v = (m.version.0 << 20) ^ (m.version.1 << 10) ^ m.version.2;
                3u32.wrapping_add(v.wrapping_mul(16))
            }
            UpdateState::Downloading => 4,
            UpdateState::ReadyToRestart(_) => 5,
            UpdateState::Failed(e) => 6 + *e as u32 * 16,
            UpdateState::RolledBack(_) => 7,
        }
    }
}

// ---------------------------------------------------------------------------
// Signature and manifest

/// True when `sig` is a valid Ed25519 signature of `msg` by one of `keys`.
fn verify_with(keys: &[[u8; 32]], msg: &[u8], sig: &[u8]) -> bool {
    let Ok(sig) = ed25519_compact::Signature::from_slice(sig) else {
        return false;
    };
    keys.iter()
        .filter(|k| **k != [0u8; 32])
        .any(|k| ed25519_compact::PublicKey::new(*k).verify(msg, &sig).is_ok())
}

/// [`verify_with`] using the keys built into the program.
pub fn verify(msg: &[u8], sig: &[u8]) -> bool {
    // Debug builds only: `VIBEKEY_UPDATE_PUBKEY` (64 hex digits) adds a test key,
    // so the updater can be exercised against a local server. Release builds
    // do not contain this code.
    #[cfg(debug_assertions)]
    if let Some(k) = std::env::var("VIBEKEY_UPDATE_PUBKEY").ok().and_then(|h| parse_hex32(h.trim())) {
        if verify_with(&[k], msg, sig) {
            return true;
        }
    }
    verify_with(&PUBLIC_KEYS, msg, sig)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: Version,
    pub asset: String,
    pub sha256: [u8; 32],
    pub size: u64,
}

impl Manifest {
    /// Name of the exe attached to the release of `v`.
    fn asset_name(v: Version) -> String {
        format!("vibekey-{v}-windows-x64.exe")
    }

    /// Where the exe is downloaded from. Built here, never read from the manifest.
    pub fn asset_url(&self) -> String {
        format!("{BASE}/download/{}/{}", self.version, self.asset)
    }

    /// Read a manifest. Call only after the signature has been verified.
    /// `key=value` lines; unknown keys and comments are ignored; the last
    /// value of a key wins. Every field is checked strictly.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, &'static str> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err("manifest too large");
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "manifest is not text")?;
        let (mut version, mut asset, mut sha, mut size) = (None, None, None, None);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = Some(v.trim());
            match k.trim().to_ascii_lowercase().as_str() {
                "version" => version = v,
                "asset" => asset = v,
                "sha256" => sha = v,
                "size" => size = v,
                _ => {}
            }
        }
        let version = Version::parse(version.ok_or("no version")?).ok_or("bad version")?;
        let asset = asset.ok_or("no asset")?;
        if asset != Manifest::asset_name(version) {
            return Err("unexpected asset name");
        }
        let sha256 = parse_hex32(sha.ok_or("no sha256")?).ok_or("bad sha256")?;
        let size: u64 = size.ok_or("no size")?.parse().map_err(|_| "bad size")?;
        if size == 0 || size > MAX_EXE_BYTES {
            return Err("size out of range");
        }
        Ok(Manifest { version, asset: asset.to_string(), sha256, size })
    }
}

fn parse_hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Marker file: tells the next start what the update did

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MarkerState {
    /// The exe was replaced; the new version has not proven itself yet.
    Pending,
    /// The new version died at start and the old one was put back.
    RolledBack,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Marker {
    pub state: MarkerState,
    pub version: Version,
}

impl Marker {
    pub fn parse(text: &str) -> Option<Marker> {
        let (mut state, mut version) = (None, None);
        for line in text.lines() {
            let Some((k, v)) = line.trim().split_once('=') else { continue };
            match k.trim() {
                "state" => {
                    state = match v.trim() {
                        "pending" => Some(MarkerState::Pending),
                        "rolled_back" => Some(MarkerState::RolledBack),
                        _ => None,
                    }
                }
                "version" => version = Version::parse(v.trim()),
                _ => {}
            }
        }
        Some(Marker { state: state?, version: version? })
    }

    pub fn to_text(self) -> String {
        let s = match self.state {
            MarkerState::Pending => "pending",
            MarkerState::RolledBack => "rolled_back",
        };
        format!("state={s}\nversion={}\n", self.version)
    }
}

// ---------------------------------------------------------------------------
// Swapping the exe

/// `vibekey.exe` + `.old` -> `vibekey.exe.old`. The suffix goes after the whole
/// file name, so a renamed exe works the same way.
fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = exe.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn old_path(exe: &Path) -> PathBuf {
    sibling(exe, ".old")
}

pub fn new_path(exe: &Path) -> PathBuf {
    sibling(exe, ".new")
}

/// Replace `exe` by `new`. A running exe cannot be overwritten, but it can be
/// renamed, so: `exe` -> `exe.old`, then `new` -> `exe`. If the second step
/// keeps failing (an antivirus scan often holds a fresh file for a moment) the
/// first step is undone and the error returned, leaving things as they were.
pub fn swap_in(exe: &Path, new: &Path) -> io::Result<()> {
    swap_in_with(exe, new, 5, Duration::from_millis(200))
}

fn swap_in_with(exe: &Path, new: &Path, attempts: u32, delay: Duration) -> io::Result<()> {
    let old = old_path(exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    let mut last = None;
    for i in 0..attempts.max(1) {
        match std::fs::rename(new, exe) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        if i + 1 < attempts {
            std::thread::sleep(delay);
        }
    }
    let _ = std::fs::rename(&old, exe);
    Err(last.unwrap_or_else(|| io::Error::other("replace failed")))
}

/// Put the old exe back. Only valid when the new exe is not running.
pub fn rollback(exe: &Path) -> io::Result<()> {
    let old = old_path(exe);
    let failed = sibling(exe, ".failed");
    let _ = std::fs::remove_file(&failed);
    std::fs::rename(exe, &failed)?;
    if let Err(e) = std::fs::rename(&old, exe) {
        let _ = std::fs::rename(&failed, exe);
        return Err(e);
    }
    let _ = std::fs::remove_file(&failed);
    Ok(())
}

/// The new version has run normally: the old exe and the marker are not needed.
pub fn confirm_healthy(exe: &Path, marker: &Path) {
    let _ = std::fs::remove_file(old_path(exe));
    let _ = std::fs::remove_file(marker);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test data only: a throwaway key pair made with `openssl genpkey -algorithm ed25519`.
    // The private half was discarded; the release key is a different key.
    const TEST_PUB: &str = "1222cb921d114c6263d5131cb1cc221379f61856c732b3864e33e6cc0153f3a0";
    const TEST_SIG: &str = "3f2c9b1892f8d6037cb91432c0ca60be755a7d8156d6cf4804539ea0e16b9e152407fab9868248a3e151eb911ca5883e43d92cefff9900bd128549efdf5d8205";
    const TEST_MANIFEST: &str = "version=0.2.0\nasset=vibekey-0.2.0-windows-x64.exe\nsha256=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\nsize=3\n";

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    fn key() -> [u8; 32] {
        unhex(TEST_PUB).try_into().unwrap()
    }

    #[test]
    fn cooldown_window() {
        let t0 = Instant::now();
        assert!(!cooling_down(None, t0));
        assert!(cooling_down(Some(t0), t0));
        assert!(cooling_down(Some(t0), t0 + CHECK_COOLDOWN - Duration::from_millis(1)));
        assert!(!cooling_down(Some(t0), t0 + CHECK_COOLDOWN));
        // A clock reading older than the stamp must not panic or count as expired.
        assert!(cooling_down(Some(t0 + Duration::from_secs(5)), t0));
    }

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let p = std::env::temp_dir().join(format!("vibekey-test-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        fn file(&self, name: &str, content: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, content).unwrap();
            p
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn version_order_and_parse() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("0.1.10") > v("0.1.9"));
        assert!(v("0.2.0") > v("0.1.99"));
        assert!(is_newer(v("0.1.4"), v("0.1.3")));
        assert!(!is_newer(v("0.1.3"), v("0.1.3")));
        assert!(!is_newer(v("0.1.2"), v("0.1.3")));
        for bad in ["v0.1.4", "0.1", "0.1.4-rc1", "0.1.4.1", "", "0..1", "a.b.c", "1.2.-3", "1.2.3 "] {
            assert!(Version::parse(bad).is_none(), "{bad}");
        }
        assert_eq!(v("1.20.3").to_string(), "1.20.3");
        assert!(Version::current() > Version(0, 0, 0));
    }

    #[test]
    fn signature_vector() {
        let (msg, sig) = (TEST_MANIFEST.as_bytes(), unhex(TEST_SIG));
        assert!(verify_with(&[key()], msg, &sig));
        // A second slot may hold another key; any slot can verify.
        assert!(verify_with(&[[7u8; 32], key()], msg, &sig));
    }

    #[test]
    fn signature_rejects_tampering() {
        let (msg, sig) = (TEST_MANIFEST.as_bytes().to_vec(), unhex(TEST_SIG));
        let mut m2 = msg.clone();
        m2[10] ^= 1;
        assert!(!verify_with(&[key()], &m2, &sig));
        let mut s2 = sig.clone();
        s2[5] ^= 0x80;
        assert!(!verify_with(&[key()], &msg, &s2));
        assert!(!verify_with(&[[9u8; 32]], &msg, &sig));
        assert!(!verify_with(&[key()], &msg, &sig[..63]));
        assert!(!verify_with(&[key()], &msg, &[]));
    }

    #[test]
    fn unset_key_never_verifies() {
        let sig = unhex(TEST_SIG);
        assert!(!verify_with(&[[0u8; 32]], TEST_MANIFEST.as_bytes(), &sig));
        // The test vector is signed by a throwaway key, never by the release key.
        assert!(!verify_with(&PUBLIC_KEYS, TEST_MANIFEST.as_bytes(), &sig));
    }

    #[test]
    fn release_key_is_set_and_well_formed() {
        // Guards against shipping the all-zero placeholder (which would make every update fail).
        assert_ne!(PUBLIC_KEYS[0], [0u8; 32]);
        // The release public key (SPKI base64 MCowBQYDK2VwAyEALPyXgf4S...) ends with these 32 bytes.
        assert_eq!(PUBLIC_KEYS[0][..4], [0x2c, 0xfc, 0x97, 0x81]);
        assert_eq!(PUBLIC_KEYS[0][28..], [0x40, 0xd4, 0xcb, 0xe1]);
    }

    #[test]
    fn manifest_parses() {
        let m = Manifest::parse(TEST_MANIFEST.as_bytes()).unwrap();
        assert_eq!(m.version, Version(0, 2, 0));
        assert_eq!(m.size, 3);
        assert_eq!(m.sha256[0], 0xba);
        assert_eq!(m.sha256[31], 0xad);
        assert_eq!(m.asset_url(), format!("{BASE}/download/0.2.0/vibekey-0.2.0-windows-x64.exe"));
        // Unknown keys, comments, CRLF and a repeated key (last wins) are fine.
        let text = TEST_MANIFEST.replace('\n', "\r\n") + "; note\nextra=1\nsize=4\n";
        assert_eq!(Manifest::parse(text.as_bytes()).unwrap().size, 4);
    }

    #[test]
    fn manifest_rejects_bad_input() {
        let ok = TEST_MANIFEST;
        let cases = [
            ok.replace("version=0.2.0", "version=v0.2.0"),
            ok.replace("version=0.2.0", "version=0.2"),
            ok.replace("version=0.2.0", "version=0.2.0-rc1"),
            ok.replace("vibekey-0.2.0-windows-x64.exe", "other.exe"),
            ok.replace("asset=vibekey-0.2.0", "asset=vibekey-0.1.0"),
            ok.replace("asset=vibekey-0.2.0-windows-x64.exe", "asset=..\\vibekey-0.2.0-windows-x64.exe"),
            ok.replace("ba7816bf8f01", "ba7816bf8f"),
            ok.replace("ba7816bf8f01", "zz7816bf8f01"),
            ok.replace("size=3", "size=0"),
            ok.replace("size=3", "size=9999999999"),
            ok.replace("size=3", "size=abc"),
            ok.replace("size=3\n", ""),
            ok.replace("sha256=", "hash="),
            String::new(),
        ];
        for (i, c) in cases.iter().enumerate() {
            assert!(Manifest::parse(c.as_bytes()).is_err(), "case {i}: {c}");
        }
        assert!(Manifest::parse(&[0xff, 0xfe]).is_err());
        assert!(Manifest::parse(&vec![b'a'; MAX_MANIFEST_BYTES + 1]).is_err());
    }

    #[test]
    fn marker_round_trip() {
        for state in [MarkerState::Pending, MarkerState::RolledBack] {
            let m = Marker { state, version: Version(1, 2, 3) };
            assert_eq!(Marker::parse(&m.to_text()), Some(m));
        }
        assert_eq!(Marker::parse(""), None);
        assert_eq!(Marker::parse("state=pending\n"), None);
        assert_eq!(Marker::parse("state=weird\nversion=1.2.3\n"), None);
        assert_eq!(Marker::parse("version=1.2.3\n"), None);
    }

    #[test]
    fn sibling_names_keep_custom_exe_names() {
        let p = Path::new("C:\\tools\\my keyboard.exe");
        assert_eq!(old_path(p), PathBuf::from("C:\\tools\\my keyboard.exe.old"));
        assert_eq!(new_path(p), PathBuf::from("C:\\tools\\my keyboard.exe.new"));
    }

    #[test]
    fn swap_in_replaces_and_keeps_old() {
        let d = TempDir::new("swap");
        let exe = d.file("vibekey.exe", "OLD");
        let new = d.file("vibekey.exe.new", "NEW");
        swap_in_with(&exe, &new, 1, Duration::ZERO).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "NEW");
        assert_eq!(std::fs::read_to_string(old_path(&exe)).unwrap(), "OLD");
        assert!(!new.exists());
    }

    #[test]
    fn swap_in_undoes_step_one_when_step_two_fails() {
        let d = TempDir::new("swapfail");
        let exe = d.file("vibekey.exe", "OLD");
        let missing = d.0.join("vibekey.exe.new"); // never created
        assert!(swap_in_with(&exe, &missing, 3, Duration::ZERO).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "OLD");
        assert!(!old_path(&exe).exists());
    }

    #[test]
    fn rollback_restores_old_exe() {
        let d = TempDir::new("rollback");
        let exe = d.file("vibekey.exe", "OLD");
        let new = d.file("vibekey.exe.new", "NEW");
        swap_in_with(&exe, &new, 1, Duration::ZERO).unwrap();
        rollback(&exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "OLD");
        assert!(!old_path(&exe).exists());
        assert!(!sibling(&exe, ".failed").exists());
    }

    #[test]
    fn rollback_without_old_leaves_exe_alone() {
        let d = TempDir::new("rollback2");
        let exe = d.file("vibekey.exe", "NEW");
        assert!(rollback(&exe).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "NEW");
    }

    #[test]
    fn confirm_healthy_removes_old_and_marker() {
        let d = TempDir::new("healthy");
        let exe = d.file("vibekey.exe", "NEW");
        d.file("vibekey.exe.old", "OLD");
        let marker = d.file(MARKER_NAME, "state=pending\nversion=1.2.3\n");
        confirm_healthy(&exe, &marker);
        assert!(exe.exists());
        assert!(!old_path(&exe).exists());
        assert!(!marker.exists());
    }

    /// A file that is open without delete sharing cannot be renamed. This is
    /// what a locked exe looks like; the swap must fail and change nothing.
    #[cfg(windows)]
    #[test]
    fn swap_in_fails_cleanly_when_exe_is_locked() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = TempDir::new("locked");
        let exe = d.file("vibekey.exe", "OLD");
        let new = d.file("vibekey.exe.new", "NEW");
        let _held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&exe).unwrap(); // FILE_SHARE_READ
        assert!(swap_in_with(&exe, &new, 1, Duration::ZERO).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "OLD");
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "NEW");
        assert!(!old_path(&exe).exists());
    }
}
