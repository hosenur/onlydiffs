//! Keeping the app current, the way Zed does it (ported from the GPUI app).
//!
//! A few seconds after launch, and every hour after that, the app asks GitHub for the newest
//! `v*` release. When one is newer than this build it downloads the archive for this Mac,
//! checks its minisign signature against the release key, unpacks it, checks the app inside
//! reports that version, and copies it over the running bundle with `rsync --delete`. The
//! toolbar then offers "Restart to Update". A running macOS app can be overwritten in place:
//! the process keeps the files it already opened, and the restart picks up the new ones.
//!
//! Only a copy running from an `.app` bundle updates itself; `cargo run` has nothing to copy
//! over, so it never checks on its own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use semver::Version;
use serde::Deserialize;

/// Where the releases are listed. Drafts are left out for anyone not signed in, so a release
/// is seen once it is published.
const RELEASES_URL: &str = "https://api.github.com/repos/hosenur/onlydiffs/releases?per_page=30";
const TAG_PREFIX: &str = "v";
/// The base64-encoded minisign public key releases are signed with
/// (`TAURI_SIGNING_PRIVATE_KEY` holds the private half).
const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDY1MUE1MDdFRDE5NTU4NTUKUldSVldKWFJmbEFhWmJwT0F0cGZPci9UdlFBM3ArZGFGWnlQcE5RT2pCS2FZS0dFSnNsMlpHa1oK";

/// Late enough to stay out of the way of the first paint and its loaders.
const FIRST_CHECK: Duration = Duration::from_secs(5);
/// Zed's interval for stable builds.
const POLL_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// How long the answer to a check someone asked for stays up.
const NOTICE_FOR: Duration = Duration::from_secs(8);
/// How long one address gets to answer before the next is tried. On some networks one of
/// GitHub's asset addresses never answers; without this a check waits out the kernel's ~75 s.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

type Result<T> = std::result::Result<T, String>;

/// The archive for this machine, e.g. `onlydiffs-aarch64.app.tar.gz`.
fn asset_name() -> String {
    format!("onlydiffs-{}.app.tar.gz", std::env::consts::ARCH)
}

/// The version this build reports. `ONLYDIFFS_PRETEND_VERSION` stands in for it, so the
/// whole update can be tried from an older-looking build.
pub fn current_version() -> Version {
    std::env::var("ONLYDIFFS_PRETEND_VERSION")
        .ok()
        .and_then(|v| Version::parse(&v).ok())
        .unwrap_or_else(|| Version::parse(env!("CARGO_PKG_VERSION")).expect("the crate version is semver"))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Idle,
    Checking,
    Downloading { version: Version, progress: Option<f32> },
    Installing { version: Version },
    /// Installed over the bundle; a restart runs it.
    Updated { version: Version },
    /// The answer to a check someone asked for. Automatic checks keep quiet.
    UpToDate,
    Errored(String),
}

/// The updater's state, shared between the window and the thread doing the work.
pub struct Updater {
    status: Mutex<Status>,
    waker: Mutex<Option<rune::Waker>>,
    busy: AtomicBool,
    /// The running bundle, or `None` when not running from one.
    bundle: Option<PathBuf>,
}

impl Updater {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            status: Mutex::new(Status::Idle),
            waker: Mutex::new(None),
            busy: AtomicBool::new(false),
            bundle: running_bundle(),
        })
    }

    pub fn set_waker(&self, waker: rune::Waker) {
        *self.waker.lock().expect("updater lock") = Some(waker);
    }

    pub fn status(&self) -> Status {
        self.status.lock().expect("updater lock").clone()
    }

    fn set(&self, status: Status) {
        *self.status.lock().expect("updater lock") = status;
        if let Some(waker) = self.waker.lock().expect("updater lock").as_ref() {
            waker();
        }
    }

    /// An answer that clears itself after a few seconds.
    fn notice(self: &Arc<Self>, status: Status) {
        self.set(status.clone());
        let this = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(NOTICE_FOR);
            if this.status() == status {
                this.set(Status::Idle);
            }
        });
    }

    /// Checks shortly after launch and then hourly, when running from a bundle.
    pub fn start(self: &Arc<Self>) {
        if self.bundle.is_none() {
            return;
        }
        let this = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(FIRST_CHECK);
            loop {
                this.check(false);
                std::thread::sleep(POLL_INTERVAL);
            }
        });
    }

    /// Looks for a newer release and installs it. `manual` is a check someone asked for, which
    /// reports its outcome; an automatic one only speaks up once there is something to restart
    /// into.
    pub fn check(self: &Arc<Self>, manual: bool) {
        if matches!(self.status(), Status::Updated { .. }) || self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(bundle) = self.bundle.clone() else {
            self.busy.store(false, Ordering::SeqCst);
            if manual {
                self.notice(Status::Errored(
                    "Updates install into the app bundle; this copy isn't running from one.".into(),
                ));
            }
            return;
        };
        if manual {
            self.set(Status::Checking);
        }
        let this = Arc::clone(self);
        std::thread::spawn(move || {
            let result = this.update(&bundle);
            this.busy.store(false, Ordering::SeqCst);
            match result {
                Ok(Some(version)) => this.set(Status::Updated { version }),
                Ok(None) if manual => this.notice(Status::UpToDate),
                Err(error) if manual => this.notice(Status::Errored(error)),
                // Offline is the normal state of a laptop; an automatic check that fails tries
                // again in an hour.
                _ => this.set(Status::Idle),
            }
        });
    }

    /// The whole update. `Ok(None)` when this build is the newest.
    fn update(&self, bundle: &Path) -> Result<Option<Version>> {
        let rt = runtime()?;
        rt.block_on(async {
            let client = client()?;
            let Some(release) = find_release(&client).await?.filter(|r| r.version > current_version())
            else {
                return Ok(None);
            };
            let version = release.version.clone();
            self.set(Status::Downloading { version: version.clone(), progress: None });
            let dir = InstallerDir::new()?;
            let archive = dir.path().join(asset_name());
            let signature = download(&client, &release, &archive, |progress| {
                self.set(Status::Downloading { version: version.clone(), progress: Some(progress) })
            })
            .await?;
            self.set(Status::Installing { version: version.clone() });
            let bytes = tokio::fs::read(&archive).await.map_err(|e| format!("reading the download: {e}"))?;
            verify(&bytes, &signature)?;
            install(&dir, &archive, &version, bundle).await?;
            Ok(Some(version))
        })
    }
}

/// The `.app` this binary runs from: `onlydiffs.app/Contents/MacOS/onlydiffs`.
fn running_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension().is_some_and(|ext| ext == "app")).then(|| app.to_path_buf())
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("could not start the update: {e}"))
}

fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        // GitHub's API refuses requests without one.
        .user_agent(concat!("onlydiffs/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("could not start the HTTP client: {e}"))
}

#[derive(Debug, Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Debug, Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
}

/// A release with an archive and a signature for this machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: Version,
    pub archive_url: String,
    pub signature_url: String,
}

/// The newest published release with an archive and a signature for this machine.
async fn find_release(client: &reqwest::Client) -> Result<Option<Release>> {
    let response = client
        .get(RELEASES_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("could not reach GitHub: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("GitHub answered {}", response.status()));
    }
    let releases: Vec<ApiRelease> =
        response.json().await.map_err(|e| format!("GitHub's release list did not parse: {e}"))?;
    Ok(newest(&releases, &asset_name()))
}

/// Old releases without this archive (the Tauri app's) never qualify.
fn newest(releases: &[ApiRelease], asset: &str) -> Option<Release> {
    let signature = format!("{asset}.sig");
    releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let version = Version::parse(r.tag_name.strip_prefix(TAG_PREFIX)?).ok()?;
            let url = |name: &str| r.assets.iter().find(|a| a.name == name).map(|a| a.browser_download_url.clone());
            Some(Release { version, archive_url: url(asset)?, signature_url: url(&signature)? })
        })
        .max_by(|a, b| a.version.cmp(&b.version))
}

/// Downloads the archive to `to`, reporting progress, and returns its signature.
async fn download(
    client: &reqwest::Client,
    release: &Release,
    to: &Path,
    progress: impl Fn(f32),
) -> Result<String> {
    use tokio::io::AsyncWriteExt as _;

    let signature =
        client.get(&release.signature_url).send().await.map_err(|e| format!("could not fetch the signature: {e}"))?;
    if !signature.status().is_success() {
        return Err(format!("the signature answered {}", signature.status()));
    }
    let signature = signature.text().await.map_err(|e| format!("could not read the signature: {e}"))?;

    let mut response =
        client.get(&release.archive_url).send().await.map_err(|e| format!("could not start the download: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("the download answered {}", response.status()));
    }
    let total = response.content_length().filter(|&n| n > 0);
    let mut file = tokio::fs::File::create(to).await.map_err(|e| format!("could not save the download: {e}"))?;
    let mut done = 0u64;
    let mut shown = -1.0_f32;
    while let Some(chunk) = response.chunk().await.map_err(|e| format!("the download stopped: {e}"))? {
        file.write_all(&chunk).await.map_err(|e| format!("could not save the download: {e}"))?;
        done += chunk.len() as u64;
        if let Some(total) = total {
            let now = (done as f32 / total as f32).min(1.0);
            // Whole percents only, so the window isn't woken for every chunk.
            if now - shown >= 0.01 {
                shown = now;
                progress(now);
            }
        }
    }
    file.flush().await.map_err(|e| format!("could not save the download: {e}"))?;
    Ok(signature)
}

/// Checks `data` against a `.sig` from `tauri signer sign`: the key and the signature are
/// minisign text wrapped in base64.
fn verify(data: &[u8], signature: &str) -> Result<()> {
    verify_with(PUBLIC_KEY, data, signature)
}

fn verify_with(public_key: &str, data: &[u8], signature: &str) -> Result<()> {
    let decode = |text: &str, what: &str| -> Result<String> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map_err(|_| format!("the {what} is not base64"))?;
        String::from_utf8(bytes).map_err(|_| format!("the {what} is not text"))
    };
    let key = minisign_verify::PublicKey::decode(&decode(public_key, "public key")?)
        .map_err(|e| format!("the public key did not parse: {e}"))?;
    let signature = minisign_verify::Signature::decode(&decode(signature, "signature")?)
        .map_err(|e| format!("the signature did not parse: {e}"))?;
    key.verify(data, &signature, true).map_err(|_| "the download's signature does not match".to_owned())
}

/// Unpacks the archive, checks the app inside reports `expected`, and copies it over the
/// running bundle.
async fn install(dir: &InstallerDir, archive: &Path, expected: &Version, bundle: &Path) -> Result<()> {
    let unpacked = dir.path().join("unpacked");
    tokio::fs::create_dir_all(&unpacked).await.map_err(|e| e.to_string())?;
    run(tokio::process::Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(&unpacked), "unpack the update")
        .await?;

    let mut apps = Vec::new();
    let mut entries = tokio::fs::read_dir(&unpacked).await.map_err(|e| e.to_string())?;
    while let Some(entry) = entries.next_entry().await.map_err(|e| e.to_string())? {
        if entry.path().extension().is_some_and(|ext| ext == "app") {
            apps.push(entry.path());
        }
    }
    let [app] = apps.as_slice() else {
        return Err(format!("the update holds {} apps, not one", apps.len()));
    };

    // The ad-hoc seal catches a damaged copy; the version catches a release whose tag and
    // build disagree, which would otherwise update forever.
    run(tokio::process::Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(app), "verify the update")
        .await?;
    let reported =
        run(tokio::process::Command::new(app.join("Contents/MacOS/onlydiffs")).arg("--version"), "run the update")
            .await?;
    if reported.trim() != expected.to_string() {
        return Err(format!("the update reports version {}, not {expected}", reported.trim()));
    }

    // The trailing slash copies the bundle's contents rather than the bundle into itself.
    let mut from = app.as_os_str().to_owned();
    from.push("/");
    run(
        tokio::process::Command::new("rsync").args(["-a", "--delete", "--exclude", "Icon?"]).arg(from).arg(bundle),
        "install the update",
    )
    .await?;
    Ok(())
}

async fn run(command: &mut tokio::process::Command, what: &str) -> Result<String> {
    let output = command.output().await.map_err(|e| format!("could not {what}: {e}"))?;
    if !output.status.success() {
        return Err(format!("could not {what}: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A scratch folder for one update, removed when dropped.
struct InstallerDir(PathBuf);

impl InstallerDir {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("onlydiffs-update-{}", std::process::id()));
        // Left over from an update that never finished.
        std::fs::remove_dir_all(&path).ok();
        std::fs::create_dir_all(&path).map_err(|e| format!("could not make a folder for the update: {e}"))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for InstallerDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// `onlydiffs check-update`: what the updater would find, without installing anything.
pub fn check_from_cli() -> i32 {
    let found = runtime().and_then(|rt| rt.block_on(async { find_release(&client()?).await }));
    let current = current_version();
    match found {
        Ok(Some(release)) if release.version > current => {
            println!("{} is available (this is {current})", release.version);
            println!("  {}", release.archive_url);
            0
        }
        Ok(Some(release)) => {
            println!("up to date: this is {current}, the newest release is {}", release.version);
            0
        }
        Ok(None) => {
            println!("no release has a signed {} yet (this is {current})", asset_name());
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, draft: bool, prerelease: bool, assets: &[&str]) -> ApiRelease {
        ApiRelease {
            tag_name: tag.into(),
            draft,
            prerelease,
            assets: assets
                .iter()
                .map(|name| ApiAsset { name: (*name).into(), browser_download_url: format!("https://x/{tag}/{name}") })
                .collect(),
        }
    }

    const A: &str = "onlydiffs-aarch64.app.tar.gz";
    const S: &str = "onlydiffs-aarch64.app.tar.gz.sig";

    #[test]
    fn the_newest_published_signed_release_wins() {
        let releases = [
            release("v0.1.20", false, false, &["onlydiffs.app.tar.gz", "latest.json"]), // Tauri
            release("native-v0.1.0", false, true, &["onlydiffs-native-aarch64.app.tar.gz"]),
            release("v0.2.0", false, false, &[A, S]),
            release("v0.2.1", false, false, &[A, S]),
            release("v0.3.0", true, false, &[A, S]),  // a draft
            release("v0.2.2", false, true, &[A, S]),  // a prerelease
            release("v0.2.3", false, false, &[A]),    // unsigned
            release("v0.2.4", false, false, &["onlydiffs-x86_64.app.tar.gz", S]),
        ];
        let found = newest(&releases, A).expect("one qualifies");
        assert_eq!(found.version, Version::new(0, 2, 1));
        assert_eq!(found.signature_url, format!("https://x/v0.2.1/{S}"));
    }

    #[test]
    fn the_old_tauri_releases_never_qualify() {
        assert_eq!(newest(&[release("v0.1.20", false, false, &["onlydiffs.app.tar.gz"])], A), None);
    }

    /// Signs the way `tauri signer sign` does, then checks it the way the app does.
    #[test]
    fn a_tauri_style_signature_verifies_and_a_tampered_file_does_not() {
        let b64 = |text: String| base64::engine::general_purpose::STANDARD.encode(text);
        let minisign::KeyPair { pk, sk } = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let data = b"the archive".to_vec();
        let signature = minisign::sign(Some(&pk), &sk, std::io::Cursor::new(&data), Some("trusted"), None).unwrap();
        let key = b64(pk.to_box().unwrap().to_string());
        let signature = b64(signature.to_string());

        verify_with(&key, &data, &signature).expect("the signature matches");
        assert!(verify_with(&key, b"something else", &signature).is_err());
    }

    #[test]
    fn the_shipped_key_parses() {
        let text = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(PUBLIC_KEY).unwrap()).unwrap();
        minisign_verify::PublicKey::decode(&text).expect("the release key parses");
    }

    /// The install half, against an archive from `scripts/bundle.sh`:
    ///
    /// ```text
    /// ./scripts/bundle.sh
    /// ONLYDIFFS_TEST_ARCHIVE=target/release/bundle/onlydiffs-aarch64.app.tar.gz \
    ///   cargo test installs_over_a_bundle -- --ignored
    /// ```
    #[test]
    #[ignore = "needs an archive from scripts/bundle.sh"]
    fn installs_over_a_bundle() {
        let archive = PathBuf::from(std::env::var("ONLYDIFFS_TEST_ARCHIVE").expect("ONLYDIFFS_TEST_ARCHIVE"));
        let version = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        runtime().unwrap().block_on(async {
            let dir = InstallerDir::new().unwrap();
            // A stand-in for the running copy: an old binary and a stray file the new bundle
            // doesn't have, which `--delete` should remove.
            let running = dir.path().join("running/onlydiffs.app");
            std::fs::create_dir_all(running.join("Contents/MacOS")).unwrap();
            std::fs::write(running.join("Contents/MacOS/onlydiffs"), "old").unwrap();
            std::fs::write(running.join("Contents/stray"), "gone after").unwrap();

            install(&dir, &archive, &version, &running).await.expect("installs");
            assert!(!running.join("Contents/stray").exists());
            let reported =
                std::process::Command::new(running.join("Contents/MacOS/onlydiffs")).arg("--version").output().unwrap();
            assert_eq!(String::from_utf8_lossy(&reported.stdout).trim(), version.to_string());

            let error = install(&dir, &archive, &Version::new(9, 9, 9), &running).await.unwrap_err();
            assert!(error.contains("not 9.9.9"), "{error}");
        });
    }
}
