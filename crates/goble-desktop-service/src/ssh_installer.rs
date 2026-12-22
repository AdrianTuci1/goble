use std::process::{Command, Output, Stdio};
use std::time::Duration;

use goble_core::cluster_key::ClusterIdentity;
use goble_core::process_guard::{run_command_with_input, run_command_with_timeout};
use goble_core::provision::{provision_worker, ProvisionConfig, SshTransport};

/// Wall-clock bound for one remote SSH probe/install helper.
const SSH_INSTALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Wall-clock bound for downloading the worker asset locally.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
/// Wall-clock bound for extracting the downloaded archive locally.
const EXTRACT_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PlatformInfo {
    pub os: String,
    pub arch: String,
    pub family: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WorkerInstallResult {
    pub platform: PlatformInfo,
    pub asset_url: String,
    pub install_log: String,
}

#[derive(Debug, Clone)]
pub struct SshCredentials {
    pub host: String,
    pub user: String,
    pub port: u16,
    pub private_key: String,
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("ssh command failed: {0}")]
    Ssh(String),
    #[error("platform detection failed: {0}")]
    PlatformDetection(String),
    #[error("asset selection failed: {0}")]
    AssetSelection(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("other: {0}")]
    Other(String),
}

pub fn detect_platform(creds: &SshCredentials) -> Result<PlatformInfo, InstallError> {
    let output = run_ssh(
        creds,
        &["curl", "-fsS", "http://localhost:8787/platform"],
        None,
    )?;
    if output.status.success() {
        let info: PlatformInfo = serde_json::from_slice(&output.stdout)
            .map_err(|e| InstallError::PlatformDetection(e.to_string()))?;
        Ok(info)
    } else {
        Err(InstallError::PlatformDetection(
            String::from_utf8_lossy(&output.stderr).to_string(),
        ))
    }
}

pub fn resolve_worker_asset(
    platform: &PlatformInfo,
    release_tag: &str,
    repo: &str,
) -> Result<String, InstallError> {
    let arch = match platform.arch.as_str() {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        other => {
            return Err(InstallError::AssetSelection(format!(
                "unsupported arch: {}",
                other
            )))
        }
    };
    let asset_name = format!("goblin-worker-{}_unknown_linux_gnu.tar.gz", arch);
    Ok(format!(
        "https://github.com/{}/releases/download/{}/{}",
        repo, release_tag, asset_name
    ))
}

pub fn install_worker(
    cluster: &ClusterIdentity,
    creds: &SshCredentials,
    release_tag: &str,
    repo: &str,
    pairing_code: &str,
) -> Result<WorkerInstallResult, InstallError> {
    let platform = detect_platform(creds)?;
    let asset_url = resolve_worker_asset(&platform, release_tag, repo)?;

    let local_binary =
        std::env::temp_dir().join(format!("goblin-{}-{}", release_tag, platform.arch));
    let download_output = run_command_with_timeout(
        download_command(&asset_url, &local_binary),
        DOWNLOAD_TIMEOUT,
        "curl",
    )
    .map_err(InstallError::Io)?;
    if !download_output.status.success() {
        return Err(InstallError::Ssh(format!(
            "failed to download asset: {}",
            String::from_utf8_lossy(&download_output.stderr)
        )));
    }

    let tar_output = run_command_with_timeout(
        extract_command(&local_binary, &std::env::temp_dir()),
        EXTRACT_TIMEOUT,
        "tar",
    )
    .map_err(InstallError::Io)?;
    if !tar_output.status.success() {
        return Err(InstallError::Ssh(format!(
            "failed to extract asset: {}",
            String::from_utf8_lossy(&tar_output.stderr)
        )));
    }

    let extracted_binary = std::env::temp_dir().join("goblin");

    let worker_id = uuid::Uuid::new_v4().to_string();
    let pairing_hash = goble_core::crypto::hash_pairing_code(pairing_code, &[0u8; 16])
        .map_err(|e| InstallError::Other(format!("failed to hash pairing code: {e}")))?;
    let config = ProvisionConfig::from_cluster_identity(
        cluster,
        &worker_id,
        &worker_id,
        &creds.host,
        "/opt/goblin",
        pairing_hash,
        extracted_binary,
    )
    .map_err(|e| InstallError::Other(format!("failed to build provision config: {e}")))?;

    let transport = SshTransport::new(&creds.host, &creds.user, None);
    provision_worker(&transport, &config).map_err(|e| InstallError::Ssh(e.to_string()))?;

    Ok(WorkerInstallResult {
        platform,
        asset_url,
        install_log: format!("provisioned worker {worker_id} at /opt/goblin"),
    })
}

fn download_command(url: &str, destination: &std::path::Path) -> Command {
    let mut cmd = Command::new("curl");
    cmd.args([
        "--connect-timeout",
        "15",
        "--max-time",
        "180",
        "--retry",
        "2",
        "--retry-delay",
        "1",
        "-fsSL",
        url,
        "-o",
        &destination.display().to_string(),
    ])
    .stdin(Stdio::null());
    cmd
}

fn extract_command(archive: &std::path::Path, destination: &std::path::Path) -> Command {
    let mut cmd = Command::new("tar");
    cmd.args([
        "-xzf",
        &archive.display().to_string(),
        "-C",
        &destination.display().to_string(),
    ])
    .stdin(Stdio::null());
    cmd
}

fn ssh_command_for(
    program: &str,
    creds: &SshCredentials,
    remote_cmd: &[&str],
) -> Command {
    let mut cmd = Command::new(program);
    cmd.arg("-o")
        .arg("StrictHostKeyChecking=no")
        .arg("-o")
        .arg("BatchMode=yes")
        .arg("-o")
        .arg("ConnectTimeout=10")
        .arg("-p")
        .arg(creds.port.to_string())
        .arg("-i")
        .arg("-")
        .arg(format!("{}@{}", creds.user, creds.host))
        .args(remote_cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn run_ssh_program(
    program: &str,
    creds: &SshCredentials,
    remote_cmd: &[&str],
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<Output, InstallError> {
    let cmd = ssh_command_for(program, creds, remote_cmd);
    run_command_with_input(cmd, stdin, timeout, "ssh").map_err(InstallError::Io)
}

fn run_ssh(
    creds: &SshCredentials,
    remote_cmd: &[&str],
    stdin: Option<&[u8]>,
) -> Result<Output, InstallError> {
    run_ssh_program("ssh", creds, remote_cmd, stdin, SSH_INSTALL_TIMEOUT)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::Instant;

    fn creds() -> SshCredentials {
        SshCredentials {
            host: "worker.example".to_string(),
            user: "deploy".to_string(),
            port: 2222,
            private_key: String::new(),
        }
    }

    #[test]
    fn installer_ssh_command_uses_batch_mode_and_explicit_options() {
        let cmd = ssh_command_for("ssh", &creds(), &["curl", "-fsS", "http://localhost:8787/platform"]);
        let args: Vec<String> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let joined = args.join(" ");
        assert!(joined.contains("BatchMode=yes"), "{joined}");
        assert!(joined.contains("ConnectTimeout=10"), "{joined}");
        assert!(joined.contains("StrictHostKeyChecking=no"), "{joined}");
        assert!(joined.contains("-p 2222"), "{joined}");
        assert!(joined.ends_with("deploy@worker.example curl -fsS http://localhost:8787/platform"), "{joined}");
        assert_eq!(cmd.get_program(), "ssh");
    }

    #[test]
    fn installer_download_and_extract_have_explicit_limits() {
        let download = download_command("https://example.test/goblin.tgz", Path::new("/tmp/out"));
        let args: Vec<String> = download
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let joined = args.join(" ");
        assert!(joined.contains("--connect-timeout 15"), "{joined}");
        assert!(joined.contains("--max-time 180"), "{joined}");
        assert!(joined.contains("--retry 2"), "{joined}");
        assert_eq!(download.get_program(), "curl");

        let extract = extract_command(Path::new("/tmp/out"), Path::new("/tmp"));
        let args: Vec<String> = extract
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec!["-xzf", "/tmp/out", "-C", "/tmp"]);
        assert_eq!(extract.get_program(), "tar");
    }

    #[test]
    fn installer_ssh_timeout_kills_the_child_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child.pid");
        let script_path = dir.path().join("fake-ssh.sh");
        let script = format!(
            "#!/bin/sh\nsleep 30 &\necho $! > '{}'\nwait\n",
            pid_file.display()
        );
        std::fs::write(&script_path, script).unwrap();
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = Instant::now();
        let error = run_ssh_program(
            script_path.to_str().unwrap(),
            &creds(),
            &["true"],
            None,
            Duration::from_millis(300),
        )
        .expect_err("hung ssh is stopped by the timeout");
        assert!(error.to_string().contains("timed out"), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "timeout enforced promptly: {:?}",
            started.elapsed()
        );
        let child_pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap_or_default()
            .trim()
            .parse()
            .expect("child pid");
        let mut gone = false;
        for _ in 0..300 {
            if !Path::new(&format!("/proc/{child_pid}")).exists() {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(gone, "child process {child_pid} survived the installer timeout");
    }
}
