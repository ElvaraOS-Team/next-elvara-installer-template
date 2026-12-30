use crate::disk::sudo;
use std::io::Write;
use std::process::{Command, Stdio};

pub fn chroot(args: &[&str]) -> anyhow::Result<()> {
    let mut full = vec!["arch-chroot", "/mnt"];
    full.extend_from_slice(args);
    sudo(&full)
}

fn pipe(args: &[&str], data: &[u8]) -> anyhow::Result<()> {
    let mut child = Command::new("sudo")
        .arg("-n")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(data);
    let status = child.wait()?;
    written?;
    anyhow::ensure!(status.success(), "{} 执行失败 ({status})", args.join(" "));
    Ok(())
}
pub fn write_system_file(mount_point: &str, path: &str, content: &str) -> anyhow::Result<()> {
    pipe(
        &["tee", &format!("{mount_point}{path}")],
        content.as_bytes(),
    )
}
pub fn configure_mirrors() -> anyhow::Result<()> {
    let path = "/etc/pacman.d/mirrorlist";
    let current = std::fs::read_to_string(path)?;
    let mut text = String::new();
    for host in [
        "mirrors.ustc.edu.cn",
        "mirrors.bfsu.edu.cn",
        "mirrors.aliyun.com",
        "mirrors.zju.edu.cn",
        "mirrors.tuna.tsinghua.edu.cn",
    ] {
        text.push_str(&format!(
            "Server = https://{host}/archlinux/$repo/os/$arch\n"
        ));
    }
    let preferred = text.clone();
    for line in current
        .lines()
        .filter(|l| !preferred.lines().any(|p| p == l.trim()))
    {
        text.push_str(line);
        text.push('\n');
    }
    if text != current {
        pipe(&["tee", path], text.as_bytes())?;
    }
    Ok(())
}
pub fn generate_fstab(mount_point: &str) -> anyhow::Result<()> {
    let out = Command::new("sudo")
        .args(["-n", "genfstab", "-U", mount_point])
        .output()?;
    anyhow::ensure!(
        out.status.success() && !out.stdout.is_empty(),
        "genfstab: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    write_system_file(mount_point, "/etc/fstab", std::str::from_utf8(&out.stdout)?)
}
pub fn create_user(username: &str, shell: &str) -> anyhow::Result<()> {
    chroot(&[
        "useradd",
        "-m",
        "-G",
        "wheel",
        "-s",
        &format!("/usr/bin/{shell}"),
        username,
    ])
}
pub fn set_passwd(mount_point: &str, user: &str, password: &str) -> anyhow::Result<()> {
    pipe(
        &["arch-chroot", mount_point, "chpasswd"],
        format!("{user}:{password}\n").as_bytes(),
    )
}
pub fn install_base(mount_point: &str, packages: &[String]) -> anyhow::Result<()> {
    let mut args = vec!["pacstrap", "-K", mount_point];
    args.extend(packages.iter().map(String::as_str));
    for attempt in 1..=3 {
        match sudo(&args) {
            Ok(()) => return Ok(()),
            Err(e) if attempt == 3 => return Err(e),
            Err(_) => std::thread::sleep(std::time::Duration::from_secs(10)),
        }
    }
    unreachable!()
}
