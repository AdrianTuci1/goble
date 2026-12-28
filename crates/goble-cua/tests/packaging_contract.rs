//! Packaging contract checks for the computer-use helper.
//!
//! Linux packaging scripts are executed against fake shipping binaries and the
//! produced `.deb`/tarball/AppDir are inspected, so a release cannot quietly
//! drop `goble-cua-helper`. The Windows/macOS scripts and release workflow are
//! checked statically because they only run on their target hosts.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn write_binary(dir: &Path, name: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\necho {name}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

struct ShippingBinaries {
    app: PathBuf,
    pty: PathBuf,
    cli: PathBuf,
    mcp: PathBuf,
    cua: PathBuf,
}

fn fake_shipping_binaries(dir: &Path) -> ShippingBinaries {
    std::fs::create_dir_all(dir).unwrap();
    ShippingBinaries {
        app: write_binary(dir, "goble-app"),
        pty: write_binary(dir, "goble-pty-daemon"),
        cli: write_binary(dir, "goble-cli"),
        mcp: write_binary(dir, "goble-mcp"),
        cua: write_binary(dir, "goble-cua-helper"),
    }
}

fn run_linux_packager(
    script: &str,
    binaries: &ShippingBinaries,
    outdir: &Path,
    extra: &[&str],
) -> String {
    let script = repo_root().join("packaging/linux").join(script);
    let output = Command::new("bash")
        .arg(&script)
        .arg("--binary")
        .arg(&binaries.app)
        .arg("--pty-daemon-binary")
        .arg(&binaries.pty)
        .arg("--cli-binary")
        .arg(&binaries.cli)
        .arg("--mcp-binary")
        .arg(&binaries.mcp)
        .arg("--cua-helper-binary")
        .arg(&binaries.cua)
        .arg("--outdir")
        .arg(outdir)
        .arg("--version")
        .arg("9.9.9")
        .args(extra)
        .output()
        .unwrap_or_else(|error| panic!("run {}: {error}", script.display()));
    assert!(
        output.status.success(),
        "{} failed:\nstdout:\n{}\nstderr:\n{}",
        script.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn linux_tarball_deb_and_appimage_include_the_cua_helper() {
    let dir = tempfile::tempdir().unwrap();
    let binaries = fake_shipping_binaries(&dir.path().join("bin"));
    let dist = dir.path().join("dist");
    std::fs::create_dir_all(&dist).unwrap();

    // .tar.gz
    run_linux_packager("make-tarball.sh", &binaries, &dist, &["--arch", "x86_64"]);
    let tarball = dist.join("goble-9.9.9-linux-x86_64.tar.gz");
    assert!(tarball.is_file(), "{}", tarball.display());
    let listing = Command::new("tar")
        .arg("-tzf")
        .arg(&tarball)
        .output()
        .expect("tar list");
    assert!(listing.status.success());
    let listing = String::from_utf8_lossy(&listing.stdout);
    assert!(
        listing
            .lines()
            .any(|line| line.ends_with("/goble-cua-helper")),
        "tarball must contain goble-cua-helper:\n{listing}"
    );
    let readme = Command::new("tar")
        .arg("-xOzf")
        .arg(&tarball)
        .arg("goble-9.9.9-linux-x86_64/README.txt")
        .output()
        .expect("tar readme");
    assert!(readme.status.success());
    let readme = String::from_utf8_lossy(&readme.stdout);
    assert!(readme.contains("goble-cua-helper"), "{readme}");

    // .deb
    run_linux_packager(
        "make-deb.sh",
        &binaries,
        &dist,
        &["--arch", "amd64", "--keep-stage"],
    );
    let deb = dist.join("goble_9.9.9_amd64.deb");
    assert!(deb.is_file(), "{}", deb.display());
    let contents = Command::new("dpkg-deb")
        .arg("--contents")
        .arg(&deb)
        .output()
        .expect("dpkg-deb --contents");
    assert!(contents.status.success());
    let contents = String::from_utf8_lossy(&contents.stdout);
    assert!(
        contents.contains("./usr/bin/goble-cua-helper"),
        "deb must contain /usr/bin/goble-cua-helper:\n{contents}"
    );
    let control = Command::new("dpkg-deb")
        .arg("--field")
        .arg(&deb)
        .arg("Recommends")
        .output()
        .expect("dpkg-deb --field");
    assert!(control.status.success());
    let control = String::from_utf8_lossy(&control.stdout);
    assert!(control.contains("libnotify-bin"), "{control}");
    assert!(control.contains("xdg-desktop-portal"), "{control}");

    // AppImage: fake appimagetool so the script's AppDir assembly runs without
    // FUSE or a download; --keep-appdir leaves the assembled tree inspectable.
    let fake_bin = dir.path().join("fake-bin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    write_binary(&fake_bin, "appimagetool");
    // The fake tool is named appimagetool but write_binary writes a runnable
    // shell stub that prints its name; make it create the requested output.
    let fake_tool = fake_bin.join("appimagetool");
    std::fs::write(
        &fake_tool,
        "#!/bin/sh\n# appimagetool <appdir> <output>\nprintf 'fake-appimage' > \"$2\"\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&fake_tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new("bash")
        .arg(repo_root().join("packaging/linux/make-appimage.sh"))
        .arg("--binary")
        .arg(&binaries.app)
        .arg("--pty-daemon-binary")
        .arg(&binaries.pty)
        .arg("--cli-binary")
        .arg(&binaries.cli)
        .arg("--mcp-binary")
        .arg(&binaries.mcp)
        .arg("--cua-helper-binary")
        .arg(&binaries.cua)
        .arg("--outdir")
        .arg(&dist)
        .arg("--version")
        .arg("9.9.9")
        .arg("--arch")
        .arg("x86_64")
        .arg("--keep-appdir")
        .env(
            "PATH",
            format!(
                "{}:{}",
                fake_bin.display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .output()
        .expect("run make-appimage.sh");
    assert!(
        output.status.success(),
        "make-appimage.sh failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let appdir_helper = dist.join("Goble.AppDir/usr/bin/goble-cua-helper");
    assert!(
        appdir_helper.is_file(),
        "AppDir must contain goble-cua-helper: {}",
        appdir_helper.display()
    );
    assert!(
        dist.join("Goble-9.9.9-x86_64.AppImage").is_file(),
        "AppImage output missing"
    );
}

#[test]
fn packaging_scripts_and_release_workflow_wire_windows_and_macos_cua_helpers() {
    let root = repo_root();
    let giss = std::fs::read_to_string(root.join("packaging/windows/goble.iss")).unwrap();
    for needle in [
        "CuaHelperBinary",
        "CuaWindowsHelperBinary",
        "CuaWindowsHelperDir",
        "DestName: \"goble-cua-helper.exe\"",
        "DestName: \"goble-cua-windows.exe\"",
    ] {
        assert!(giss.contains(needle), "goble.iss missing {needle}");
    }
    let windows =
        std::fs::read_to_string(root.join("packaging/windows/build-installer.ps1")).unwrap();
    for needle in [
        "[string]$CuaHelperBinary",
        "[string]$CuaWindowsHelperBinary",
        "[string]$CuaWindowsHelperDir",
        "'goble-cua-helper'",
        "'goble-cua-windows'",
        "/DCuaHelperBinary=",
        "/DCuaWindowsHelperBinary=",
        "/DCuaWindowsHelperDir=",
    ] {
        assert!(
            windows.contains(needle),
            "build-installer.ps1 missing {needle}"
        );
    }

    let macos = std::fs::read_to_string(root.join("packaging/macos/make-bundle.sh")).unwrap();
    for needle in [
        "CUA_HELPER_NAME",
        "--cua-helper-binary",
        "--cua-helper-app",
        "Contents/Helpers",
        "goble-cua-native",
    ] {
        assert!(macos.contains(needle), "make-bundle.sh missing {needle}");
    }

    // The release workflow changes are carried in docs/workflow-patches when
    // the branch is pushed with an OAuth token that lacks the `workflow` scope
    // (GitHub rejects workflow edits from such tokens). Accept either the
    // applied workflow or the exact patch that is ready to apply, and make sure
    // the patch still applies cleanly to the current workflow.
    let release = std::fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    let release_patch =
        std::fs::read_to_string(root.join("docs/workflow-patches/release.yml.patch")).unwrap();
    let release_needles = [
        "-p goble-app --features webview",
        "-p goble-pty -p goble-cli -p goble-mcp -p goble-cua",
        "--cua-helper-binary",
        "--cua-helper-app",
        "build-macos-cua-helper.sh",
        "cua-windows-build.ps1",
        "-SkipFixture",
        "actions/setup-dotnet@v4",
        "-CuaHelperBinary",
        "-CuaWindowsHelperBinary",
        "-CuaWindowsHelperDir",
    ];
    let mut applied = true;
    for needle in release_needles {
        if release.contains(needle) {
            continue;
        }
        applied = false;
        assert!(
            release_patch.contains(needle),
            "neither release.yml nor docs/workflow-patches/release.yml.patch contains {needle}"
        );
    }
    if !applied {
        let check = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["apply", "--check", "docs/workflow-patches/release.yml.patch"])
            .output()
            .expect("run git apply --check");
        assert!(
            check.status.success(),
            "docs/workflow-patches/release.yml.patch no longer applies cleanly:\n{}",
            String::from_utf8_lossy(&check.stderr)
        );
    }

    let cua_script = std::fs::read_to_string(root.join("scripts/cua-windows-build.ps1")).unwrap();
    assert!(cua_script.contains("[string]$OutputDirectory"));
}
