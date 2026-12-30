//! Shared software resolver. All entry points use the same explicit list.
use crate::system::chroot;
use anyhow::{ensure, Context, Result};
use std::process::Command;

pub const KERNELS: &[&str] = &["linux", "linux-lts", "linux-zen", "linux-hardened"];
pub const SHELLS: &[&str] = &["bash", "zsh", "fish"];
pub const LOCALES: &[&str] = &[
    "zh_CN.UTF-8",
    "en_US.UTF-8",
    "zh_TW.UTF-8",
    "ja_JP.UTF-8",
    "de_DE.UTF-8",
    "fr_FR.UTF-8",
];
pub const DESKTOPS: &[&str] = &[
    "仅命令行",
    "KDE Plasma",
    "GNOME",
    "Xfce",
    "Cinnamon",
    "MATE",
];
pub const GROUPS: &[(&str, &str)] = &[
    ("开发工具", "base-devel git neovim ripgrep"),
    ("网络工具", "openssh curl wget bind"),
    (
        "中文输入",
        "fcitx5 fcitx5-chinese-addons fcitx5-gtk fcitx5-qt noto-fonts-cjk",
    ),
    ("多媒体", "vlc ffmpeg mpv"),
    ("办公", "libreoffice-fresh hunspell"),
    ("压缩工具", "zip unzip 7zip"),
    ("系统监控", "btop htop fastfetch"),
    ("容器", "docker docker-compose"),
];
pub const COMMON:&str="firefox chromium git vim nano neovim openssh tmux htop btop curl wget rsync unzip zip 7zip tree bat fd ripgrep fzf jq fastfetch python rust go nodejs npm gcc cmake docker docker-compose podman code thunderbird libreoffice-fresh gimp inkscape blender krita obs-studio vlc mpv ffmpeg filezilla dolphin thunar nautilus kitty alacritty foot konsole starship zoxide zsh fish bash networkmanager iwd bluez bluez-utils cups flatpak timeshift gparted noto-fonts-cjk fcitx5 mesa vulkan-radeon vulkan-intel";
pub fn names(text: &str) -> Result<Vec<String>> {
    let mut result = vec![];
    for name in text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，'))
        .filter(|n| !n.is_empty())
    {
        ensure!(
            name.len() <= 255
                && !name.starts_with(['-', '.'])
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"@_+.-".contains(&c)),
            "无效包名 {name}，只接受仓库包名"
        );
        if !result.iter().any(|s| s == name) {
            result.push(name.to_owned())
        }
    }
    ensure!(result.len() <= 2048, "一次最多指定 2048 个包");
    Ok(result)
}
#[derive(Default)]
pub struct Options {
    pub kernel: usize,
    pub shell: usize,
    pub desktop: usize,
    pub locale: usize,
    pub headers: bool,
    pub ssh: bool,
    pub bluetooth: bool,
    pub iwd: bool,
    pub printing: bool,
    pub extra: String,
}
#[derive(Debug)]
pub struct Software {
    pub kernel: &'static str,
    pub shell: &'static str,
    pub desktop: &'static str,
    pub locale: &'static str,
    pub packages: Vec<String>,
    pub services: Vec<&'static str>,
    pub manager: Option<&'static str>,
}
impl Options {
    pub fn resolve(&self, fs: &str, efi: bool) -> Result<Software> {
        let kernel = *KERNELS.get(self.kernel).context("请选择内核")?;
        let shell = *SHELLS.get(self.shell).context("请选择 Shell")?;
        let locale = *LOCALES.get(self.locale).context("请选择语言")?;
        let desktop = *DESKTOPS.get(self.desktop).context("请选择桌面")?;
        let mut all = include_str!("../custom/packages.txt")
            .lines()
            .map(|s| s.split('#').next().unwrap())
            .collect::<Vec<_>>()
            .join(" ");
        let mut add = |s: &str| {
            all.push(' ');
            all.push_str(s)
        };
        add(kernel);
        add(shell);
        if self.headers {
            add(&format!("{kernel}-headers"))
        }
        if efi {
            add("efibootmgr dosfstools")
        }
        add(match fs {
            "ext4" => "e2fsprogs",
            "btrfs" => "btrfs-progs",
            "xfs" => "xfsprogs",
            "f2fs" => "f2fs-tools",
            _ => anyhow::bail!("未知文件系统"),
        });
        let cpu = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        if cpu.contains("GenuineIntel") {
            add("intel-ucode")
        } else if cpu.contains("AuthenticAMD") {
            add("amd-ucode")
        }
        let mut services = vec!["NetworkManager"];
        if self.iwd {
            add("iwd");
            services.push("iwd")
        } else {
            add("wpa_supplicant")
        }
        if self.ssh {
            add("openssh");
            services.push("sshd")
        }
        if self.bluetooth {
            add("bluez bluez-utils");
            services.push("bluetooth")
        }
        if self.printing {
            add("cups");
            services.push("cups")
        }
        if self.desktop != 0 {
            add("mesa pipewire pipewire-pulse wireplumber noto-fonts xorg-server");
            if locale.starts_with("zh") || locale.starts_with("ja") {
                add("noto-fonts-cjk")
            }
        }
        let manager = match self.desktop {
            0 => None,
            1 => {
                add("plasma-meta dolphin konsole sddm");
                Some("sddm")
            }
            2 => {
                add("gnome-shell gnome-session gnome-control-center nautilus gnome-console gdm");
                Some("gdm")
            }
            other => {
                add("lightdm lightdm-gtk-greeter");
                add(match other{
                3=>"xfce4-session xfwm4 xfce4-panel xfdesktop xfce4-settings xfce4-terminal thunar",
                4=>"cinnamon nemo xterm",
                _=>"mate-session-manager mate-panel mate-control-center mate-settings-daemon marco caja mate-terminal"
            });
                Some("lightdm")
            }
        };
        if let Some(dm) = manager {
            services.push(dm)
        }
        add(&self.extra);
        let packages = names(&all)?;
        Ok(Software {
            kernel,
            shell,
            locale,
            desktop,
            services,
            manager,
            packages,
        })
    }
}
impl Software {
    pub fn summary(&self) -> String {
        format!(
            "{} · {} · {} · {} 个包",
            self.kernel,
            self.desktop,
            self.shell,
            self.packages.len()
        )
    }
    pub fn verify_packages(&self) -> Result<()> {
        // An empty local database makes pacman resolve dependencies for a fresh system.
        let dir = Command::new("sudo")
            .args(["-n", "mktemp", "-d", "/tmp/elvara-pacman.XXXXXXXX"])
            .output()?;
        ensure!(dir.status.success(), "无法创建临时数据库");
        let path = String::from_utf8(dir.stdout)?.trim().to_owned();
        ensure!(
            path.strip_prefix("/tmp/elvara-pacman.")
                .is_some_and(|s| s.len() == 8 && s.bytes().all(|c| c.is_ascii_alphanumeric())),
            "临时路径异常"
        );
        let result = (|| -> Result<()> {
            crate::disk::sudo(&["chmod", "755", &path])?;
            let mut cmd = vec![
                "pacman",
                "--dbpath",
                &path,
                "--logfile",
                "/dev/null",
                "--noconfirm",
                "-Syp",
                "--print-format",
                "%n",
            ];
            cmd.extend(self.packages.iter().map(String::as_str));
            crate::disk::sudo(&cmd).context("仓库同步或包依赖检查失败，尚未修改目标磁盘")
        })();
        crate::disk::sudo(&["rm", "-rf", "--", &path])?;
        result
    }
    pub fn enable(&self) -> Result<()> {
        if self.services.contains(&"iwd") {
            chroot(&["mkdir", "-p", "/etc/NetworkManager/conf.d"])?;
            crate::system::write_system_file(
                "/mnt",
                "/etc/NetworkManager/conf.d/iwd.conf",
                "[device]\nwifi.backend=iwd\n",
            )?;
        }
        for unit in &self.services {
            chroot(&["systemctl", "enable", unit])?;
        }
        if self.manager.is_some() {
            chroot(&["systemctl", "set-default", "graphical.target"])?;
        }
        Ok(())
    }
    pub fn verify_boot(&self) -> Result<()> {
        chroot(&["mkinitcpio", "-P"])?;
        chroot(&["grub-mkconfig", "-o", "/boot/grub/grub.cfg"])?;
        let cfg = std::fs::read_to_string("/mnt/boot/grub/grub.cfg")?;
        for file in [
            format!("vmlinuz-{}", self.kernel),
            format!("initramfs-{}.img", self.kernel),
        ] {
            ensure!(
                cfg.contains(&file) && std::fs::metadata(format!("/mnt/boot/{file}"))?.len() > 0,
                "启动文件或引导项缺失 {file}"
            );
        }
        crate::system::write_system_file(
            "/mnt",
            "/var/log/installer-packages.txt",
            &self.packages.join("\n"),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profiles() {
        for kernel in 0..KERNELS.len() {
            for desktop in 0..DESKTOPS.len() {
                let p = Options {
                    kernel,
                    desktop,
                    headers: true,
                    ..Default::default()
                }
                .resolve("btrfs", true)
                .unwrap();
                assert!(p.packages.contains(&format!("{}-headers", p.kernel)));
                assert_eq!(p.manager.is_some(), desktop > 0);
                assert!(p.packages.contains(&"btrfs-progs".into()));
                assert!(!p.services.contains(&"sshd"));
            }
        }
    }
    #[test]
    fn custom_packages() {
        let p = Options {
            extra: "git git，vim,\n7zip".into(),
            ssh: true,
            ..Default::default()
        }
        .resolve("xfs", false)
        .unwrap();
        assert_eq!(p.packages.iter().filter(|n| *n == "git").count(), 1);
        assert!(p.services.contains(&"sshd"));
        assert!(p.packages.contains(&"7zip".into()));
        for bad in ["--root", "../pkg", "x;id", "https://example.org"] {
            assert!(names(bad).is_err())
        }
    }
}
