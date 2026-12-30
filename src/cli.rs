use super::*;
use std::io::{self, IsTerminal, Write};

fn ask(prompt: &str, default: &str) -> Result<String> {
    print!("{prompt} ");
    io::stdout().flush()?;
    let mut s = String::new();
    ensure!(io::stdin().read_line(&mut s)? > 0, "输入结束，已取消");
    Ok(if s.trim().is_empty() {
        default
    } else {
        s.trim()
    }
    .into())
}
fn yes(prompt: &str) -> Result<bool> {
    Ok(ask(prompt, "n")?.eq_ignore_ascii_case("y"))
}
fn select(prompt: &str, items: &[String]) -> Result<usize> {
    ensure!(!items.is_empty(), "没有可选择的{prompt}");
    for (i, item) in items.iter().enumerate() {
        println!("{} · {}", i + 1, item)
    }
    loop {
        if let Ok(n) = ask(prompt, "")?.parse::<usize>() {
            if (1..=items.len()).contains(&n) {
                return Ok(n - 1);
            }
        }
        println!("请输入列表中的编号");
    }
}
fn secret(prompt: &str) -> Result<String> {
    let out = std::process::Command::new("systemd-ask-password")
        .args(["--timeout=0", prompt])
        .stdout(std::process::Stdio::piped())
        .spawn()?
        .wait_with_output()?;
    ensure!(out.status.success(), "密码输入已取消");
    Ok(String::from_utf8(out.stdout)?
        .trim_end_matches(['\n', '\r'])
        .to_string())
}
pub fn run(demo: bool) -> Result<()> {
    let mode = if demo { "uefi" } else { efi::get_boot_mode() };
    let devices = if demo {
        println!("预览模式，使用模拟磁盘。");
        vec![efi::sample()]
    } else {
        ensure!(io::stdin().is_terminal(), "请从交互式终端运行");
        ensure!(util::check_network(), "请先连接网络");
        efi::get_disk_data()?
    };
    let device = devices[select(
        "目标磁盘",
        &devices
            .iter()
            .map(|d| format!("{} {} {}", d.name, d.size, d.model.as_deref().unwrap_or("")))
            .collect::<Vec<_>>(),
    )?]
    .clone();
    let layout = select(
        "分区方式",
        &[
            "格式化已有根分区".into(),
            "使用 GPT 空闲空间".into(),
            "清空整个磁盘".into(),
        ],
    )?;
    let (mut part, mut esp, mut size) = (-1, 0, String::new());
    if layout == 0 {
        part = select(
            "根分区",
            &device
                .roots()
                .map(|p| {
                    format!(
                        "{} {} {}",
                        p.name,
                        p.size,
                        p.fstype.as_deref().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>(),
        )? as i32;
        if mode != "boot" {
            esp = select("EFI 分区", &device.esps())? as i32;
        }
    } else if layout == 1 {
        size = ask("根分区 GiB（留空使用剩余空间）", "")?;
    }
    let plan = device.choose(layout as i32, part, mode != "boot", esp, &size)?;
    let fs_type = ask("文件系统 [ext4] / btrfs / xfs / f2fs", "ext4")?;
    ensure!(
        matches!(fs_type.as_str(), "ext4" | "btrfs" | "xfs" | "f2fs"),
        "文件系统无效"
    );
    let username = ask("用户名", "")?;
    let hostname = ask("主机名 [archlinux]", "archlinux")?;
    let password = if demo {
        "preview".into()
    } else {
        secret("登录密码（同时设置 root 密码）")?
    };
    let repeat = if demo {
        password.clone()
    } else {
        secret("确认密码")?
    };
    account(&username, &hostname, &password, &repeat)?;
    let timezone = ask("时区 [Asia/Shanghai]", "Asia/Shanghai")?;
    let kb_layout = ask("键盘 [us]", "us")?;
    ensure!(
        !timezone.contains("..")
            && !timezone.starts_with('/')
            && timezone
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/_+-".contains(&c))
            && (demo
                || std::path::Path::new("/usr/share/zoneinfo")
                    .join(&timezone)
                    .is_file()),
        "时区无效"
    );
    ensure!(
        kb_layout
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
        "键盘布局无效"
    );
    let mut options = custom::Options {
        kernel: select("内核", &labels(custom::KERNELS))?,
        desktop: select("桌面", &labels(custom::DESKTOPS))?,
        shell: select("用户 Shell", &labels(custom::SHELLS))?,
        locale: select("系统语言", &labels(custom::LOCALES))?,
        headers: yes("内核头文件？[y/N]")?,
        ssh: yes("允许 SSH 远程登录？[y/N]")?,
        bluetooth: yes("蓝牙？[y/N]")?,
        printing: yes("打印服务？[y/N]")?,
        iwd: yes("使用 iwd？[y/N]")?,
        extra: String::new(),
    };
    for (i, (title, names)) in custom::GROUPS.iter().enumerate() {
        println!("{} · {title} · {names}", i + 1);
    }
    for n in ask("软件组编号（空格分隔，留空跳过）", "")?.split_whitespace() {
        let i = n
            .parse::<usize>()?
            .checked_sub(1)
            .ok_or_else(|| anyhow::anyhow!("软件组编号无效"))?;
        options.extra.push_str(
            custom::GROUPS
                .get(i)
                .ok_or_else(|| anyhow::anyhow!("软件组编号无效"))?
                .1,
        );
        options.extra.push(' ');
    }
    options.extra += &ask("附加 pacman 软件包（空格或逗号分隔）", "")?;
    let software = options.resolve(&fs_type, mode != "boot")?;
    println!(
        "软件包 · {}\n服务 · {}",
        software.packages.join(" "),
        software.services.join(" ")
    );
    let use_mirrors = yes("国内镜像？[y/N]")?;
    let dest = match &plan {
        Plan::Partition { root, esp } => {
            println!("格式化 {root}，EFI {esp:?}");
            root
        }
        Plan::Add(_) => {
            println!("新建 EFI 和根分区，留空使用剩余空间 {size} GiB");
            &device.name
        }
        Plan::Whole => {
            println!("将清空整个磁盘 {}", device.name);
            &device.name
        }
    };
    println!(
        "{}@{} · {mode} · {fs_type} · {} · {timezone} · {kb_layout}",
        username,
        hostname,
        software.summary()
    );
    ensure!(
        ask(&format!("输入 {dest} 确认，其他输入取消"), "")? == *dest,
        "安装已取消"
    );
    let cfg = InstallConfig {
        device,
        plan,
        boot_mode: mode.into(),
        fs_type,
        username,
        password,
        hostname,
        timezone,
        kb_layout,
        use_mirrors,
        software,
    };
    let cb: ProgressFn = Box::new(|pct, _, line| println!("{:.0}% {line}", pct * 100.));
    let cancel = AtomicBool::new(false);
    if demo {
        simulate(&cb, &cancel, &cfg)
    } else {
        do_install(&cfg, &cb, &cancel)
    }
    .map_err(anyhow::Error::msg)
}
