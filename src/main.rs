use anyhow::{ensure, Result};
use efi::{Device, Plan};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
};
slint::include_modules!();
mod cli;
mod custom;
mod disk;
mod efi;
mod system;
mod util;

fn list(data: Vec<String>) -> ModelRc<SharedString> {
    Rc::new(VecModel::from(
        data.into_iter().map(SharedString::from).collect::<Vec<_>>(),
    ))
    .into()
}
type Snapshot = Rc<RefCell<Vec<Device>>>;

fn network(w: &MainWindow, connect: bool) {
    if w.get_busy() {
        return;
    }
    let demo = w.get_demo();
    let ssid = w
        .get_networks()
        .row_data(w.get_wifi() as usize)
        .map(|s| s.to_string());
    let pass = w.get_wifi_pass().to_string();
    w.set_wifi_pass("".into());
    w.set_busy(true);
    w.set_online(false);
    w.set_notice("".into());
    let weak = w.as_weak();
    thread::spawn(move || {
        let result = (|| -> Result<(bool, Vec<String>)> {
            if demo {
                return Ok((true, vec![]));
            }
            if connect {
                util::connect_wifi(&ssid.ok_or_else(|| anyhow::anyhow!("请选择网络"))?, &pass)?;
            }
            if util::check_network() {
                return Ok((true, vec![]));
            }
            Ok((
                false,
                util::scan_wifi()?.into_iter().map(|(s, _)| s).collect(),
            ))
        })();
        let _ = weak.upgrade_in_event_loop(move |win| {
            win.set_busy(false);
            match result {
                Ok((online, names)) => {
                    win.set_online(online);
                    if !online && names.is_empty() {
                        win.set_notice("未检测到可用网络，请检查网线或使用系统网络设置。".into());
                    }
                    win.set_networks(list(names));
                    win.set_wifi(0);
                }
                Err(e) => win.set_notice(e.to_string().into()),
            }
        });
    });
}

thread_local! {static DISKS:Snapshot=Rc::default();}
fn scan(w: &MainWindow) {
    w.set_busy(true);
    w.set_disk(-1);
    w.set_part(-1);
    w.set_layout_mode(0);
    w.set_disks(list(vec![]));
    w.set_notice("".into());
    let demo = w.get_demo();
    let weak = w.as_weak();
    thread::spawn(move || {
        let data = if demo {
            Ok(vec![efi::sample()])
        } else {
            efi::get_disk_data()
        };
        let _ = weak.upgrade_in_event_loop(move |win| {
            win.set_busy(false);
            match data {
                Ok(devices) => {
                    if devices.is_empty() {
                        win.set_notice("没有找到磁盘，请连接设备后刷新。".into());
                    }
                    win.set_disks(list(
                        devices
                            .iter()
                            .map(|d| {
                                format!(
                                    "{}    ·    {}    {}",
                                    d.name,
                                    d.size,
                                    d.model.as_deref().unwrap_or("")
                                )
                            })
                            .collect(),
                    ));
                    DISKS.with(|s| *s.borrow_mut() = devices);
                }
                Err(e) => win.set_notice(e.to_string().into()),
            }
        });
    });
}
fn selected(w: &MainWindow) -> Result<Device> {
    DISKS
        .with(|s| s.borrow().get(w.get_disk() as usize).cloned())
        .ok_or_else(|| anyhow::anyhow!("请重新选择磁盘"))
}
fn account(user: &str, host: &str, password: &str, repeat: &str) -> Result<()> {
    ensure!(
        user != "root"
            && user.len() <= 32
            && user.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            && user
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-".contains(c)),
        "用户名应以小写字母或下划线开头，可含数字和短横线，最长 32 字符，不能为 root"
    );
    ensure!(
        !host.is_empty()
            && host.len() <= 63
            && !host.starts_with('-')
            && !host.ends_with('-')
            && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "主机名限 1–63 位英文字母、数字及中间的短横线"
    );
    ensure!(
        !password.is_empty() && !password.contains(['\r', '\n', '\0']),
        "请输入有效密码"
    );
    ensure!(password == repeat, "两次输入的密码不一致");
    Ok(())
}
struct InstallConfig {
    device: Device,
    plan: Plan,
    boot_mode: String,
    fs_type: String,
    username: String,
    password: String,
    hostname: String,
    timezone: String,
    kb_layout: String,
    use_mirrors: bool,
    software: custom::Software,
}
fn config(w: &MainWindow) -> Result<InstallConfig> {
    account(
        &w.get_username(),
        &w.get_hostname(),
        &w.get_password(),
        &w.get_password_confirm(),
    )?;
    let device = selected(w)?;
    let plan = device.choose(
        w.get_layout_mode(),
        w.get_part(),
        w.get_boot() != "BIOS",
        w.get_esp(),
        &w.get_root_size(),
    )?;
    let item = |m: ModelRc<SharedString>, i: i32| {
        m.row_data(i as usize)
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow::anyhow!("请检查系统选项"))
    };
    Ok(InstallConfig {
        device,
        plan,
        boot_mode: efi::get_boot_mode().into(),
        fs_type: item(w.get_fs_list(), w.get_fs_index())?,
        username: w.get_username().into(),
        password: w.get_password().into(),
        hostname: w.get_hostname().into(),
        timezone: item(w.get_timezone_list(), w.get_timezone_index())?,
        kb_layout: item(w.get_kb_layout_values(), w.get_kb_layout_index())?,
        use_mirrors: w.get_use_mirrors(),
        software: custom::Options {
            kernel: w.get_kernel() as usize,
            desktop: w.get_desktop() as usize,
            locale: w.get_locale() as usize,
            shell: w.get_shell() as usize,
            headers: w.get_headers(),
            ssh: w.get_ssh(),
            bluetooth: w.get_bluetooth(),
            printing: w.get_printing(),
            iwd: w.get_iwd(),
            extra: w.get_extra().into(),
        }
        .resolve(
            &item(w.get_fs_list(), w.get_fs_index())?,
            w.get_boot() != "BIOS",
        )?,
    })
}
fn next(w: &MainWindow, cancel: Arc<AtomicBool>) -> Result<()> {
    if w.get_busy() {
        return Ok(());
    }
    w.set_notice("".into());
    match w.get_page() {
        0 => {
            w.set_page(1);
            network(w, false);
        }
        1 => {
            ensure!(w.get_online(), "请先连接网络");
            w.set_page(2);
            scan(w);
        }
        2 => {
            let d = selected(w)?;
            w.set_parts(list(
                d.roots()
                    .map(|p| {
                        format!(
                            "{}   ·   {}   ·   {}",
                            p.name,
                            p.size,
                            p.fstype.as_deref().unwrap_or("未知")
                        )
                    })
                    .collect(),
            ));
            w.set_part(-1);
            w.set_layout_mode(0);
            w.set_esps(list(d.esps()));
            w.set_esp(if d.esps().len() == 1 { 0 } else { -1 });
            w.set_root_size("".into());
            w.set_page(3);
        }
        3 => {
            selected(w)?.choose(
                w.get_layout_mode(),
                w.get_part(),
                w.get_boot() != "BIOS",
                w.get_esp(),
                &w.get_root_size(),
            )?;
            w.set_page(4);
        }
        4 => {
            account(
                &w.get_username(),
                &w.get_hostname(),
                &w.get_password(),
                &w.get_password_confirm(),
            )?;
            w.set_page(5);
        }
        5 => {
            w.set_page(6);
        }
        6 | 7 => {
            let cfg = config(w)?;
            let dest = match &cfg.plan {
                Plan::Whole | Plan::Add(_) => &cfg.device.name,
                Plan::Partition { root, .. } => root,
            };
            if w.get_page() == 6 {
                w.set_summary(cfg.software.summary().into());
                w.set_services(cfg.software.services.join(" · ").into());
                w.set_details(cfg.software.packages.join("\n").into());
                w.set_esp_note(match &cfg.plan {
                    Plan::Add(n) => format!(
                        "新建 EFI 1 GiB，根分区 {}",
                        n.map(|v| format!("{v} GiB"))
                            .unwrap_or("使用剩余连续空间".into())
                    )
                    .into(),
                    Plan::Partition { esp: Some(e), .. } => {
                        format!("引导文件将写入 {e}，此分区不会被格式化。").into()
                    }
                    _ => "".into(),
                });
                w.set_destination(dest.as_str().into());
                w.set_confirmation("".into());
                w.set_page(7);
            } else {
                ensure!(w.get_confirmation().as_str() == dest, "设备路径不匹配");
                w.set_page(8);
                w.set_password("".into());
                w.set_password_confirm("".into());
                start(w, cfg, cancel);
            }
        }
        _ => {}
    }
    Ok(())
}
fn labels(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}
fn add_names(w: &MainWindow, value: &str) {
    match custom::names(&format!("{} {value}", w.get_extra())) {
        Ok(names) => {
            w.set_extra(names.join(" ").into());
            w.set_notice("".into());
        }
        Err(e) => w.set_notice(e.to_string().into()),
    }
}
fn software_controls(w: &MainWindow, demo: bool) {
    w.set_desktops(list(labels(custom::DESKTOPS)));
    w.set_kernels(list(labels(custom::KERNELS)));
    w.set_locales(list(labels(custom::LOCALES)));
    w.set_shells(list(labels(custom::SHELLS)));
    w.set_groups(list(
        custom::GROUPS
            .iter()
            .map(|(name, _)| name.to_string())
            .collect(),
    ));
    w.set_catalog(list(custom::names(custom::COMMON).unwrap()));
    let weak = w.as_weak();
    w.on_search(move |query| {
        if let Some(w) = weak.upgrade() {
            let q = query.trim().to_lowercase();
            let data = w.get_catalog();
            let mut hits = data.iter().filter(|n| n.contains(&q)).collect::<Vec<_>>();
            if !q.is_empty() {
                hits.sort_by_key(|n| (!n.starts_with(&q), n.len()))
            }
            w.set_matches(list(
                hits.into_iter().take(100).map(|s| s.to_string()).collect(),
            ));
            w.set_hit(0);
        }
    });
    let weak = w.as_weak();
    w.on_add_group(move |i| {
        if let (Some(w), Some((_, names))) = (weak.upgrade(), custom::GROUPS.get(i as usize)) {
            add_names(&w, names)
        }
    });
    let weak = w.as_weak();
    w.on_add_package(move |i| {
        if let Some(w) = weak.upgrade() {
            if let Some(n) = w.get_matches().row_data(i as usize) {
                add_names(&w, &n)
            }
        }
    });
    w.set_catalog_info("常用包示例 · 也可直接输入任意仓库包名".into());
    w.invoke_search("".into());
    if !demo {
        let weak = w.as_weak();
        thread::spawn(move || {
            if let Ok(out) = std::process::Command::new("pacman").arg("-Slq").output() {
                if !out.status.success() {
                    return;
                }
                let mut names = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                names.sort();
                names.dedup();
                if names.is_empty() {
                    return;
                }
                let _ = weak.upgrade_in_event_loop(move |w| {
                    w.set_catalog_info(
                        format!("本机仓库索引 · {} 个包 · 显示前 100 项", names.len()).into(),
                    );
                    w.set_catalog(list(names));
                    w.invoke_search(w.get_query());
                });
            }
        });
    }
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.iter()
            .all(|a| matches!(a.as_str(), "--preview" | "--cli" | "--tty" | "--gui")),
        "用法：next-elvara-installer [--preview] [--cli | --gui]"
    );
    let demo = !cfg!(target_os = "linux") || args.iter().any(|a| a == "--preview");
    let headless = cfg!(target_os = "linux")
        && std::env::var_os("DISPLAY").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none();
    if args.iter().any(|a| a == "--cli" || a == "--tty")
        || (headless && !args.iter().any(|a| a == "--gui"))
    {
        return cli::run(demo);
    }
    let ui = MainWindow::new()?;
    software_controls(&ui, demo);
    ui.set_demo(demo);
    ui.set_boot(if demo {
        "UEFI".into()
    } else {
        match efi::get_boot_mode() {
            "boot" => "BIOS",
            "uefi32" => "UEFI 32",
            _ => "UEFI",
        }
        .into()
    });
    let flag = Arc::new(AtomicBool::new(false));
    let weak = ui.as_weak();
    let cancel = flag.clone();
    ui.on_next(move || {
        if let Some(w) = weak.upgrade() {
            if let Err(e) = next(&w, cancel.clone()) {
                w.set_notice(e.to_string().into())
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_back(move || {
        if let Some(w) = weak.upgrade() {
            if w.get_busy() || w.get_page() == 8 {
                return;
            }
            if matches!(w.get_page(), 0 | 9) {
                let _ = w.hide();
            } else {
                w.set_notice("".into());
                w.set_page(w.get_page() - 1);
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_refresh(move || {
        if let Some(w) = weak.upgrade() {
            if w.get_page() == 1 {
                network(&w, false)
            } else {
                scan(&w)
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_connect(move || {
        if let Some(w) = weak.upgrade() {
            network(&w, true)
        }
    });
    let weak = ui.as_weak();
    ui.on_cancel(move || {
        if let Some(w) = weak.upgrade() {
            flag.store(true, Ordering::Relaxed);
            w.set_stopping(true);
            w.set_notice("将在当前操作结束后停止，已写入的数据无法撤销。".into());
        }
    });
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(w) = weak.upgrade() {
            if w.get_page() == 8 {
                w.set_notice("安装中，请先请求停止并等待卸载完成。".into());
                return slint::CloseRequestResponse::KeepWindowShown;
            }
        }
        slint::CloseRequestResponse::HideWindow
    });
    let weak = ui.as_weak();
    ui.on_reboot(move || {
        if let Some(w) = weak.upgrade() {
            if !demo
                && w.get_success()
                && !std::process::Command::new("sudo")
                    .args(["-n", "reboot"])
                    .status()
                    .is_ok_and(|s| s.success())
            {
                w.set_notice("请通过系统菜单重启。".into())
            }
        }
    });
    ui.run()?;
    Ok(())
}
type ProgressFn = Box<dyn Fn(f32, String, String) + Send>;
fn append(w: &MainWindow, line: &str) {
    let mut text = w.get_log_text().to_string();
    text.push_str(line);
    if !text.ends_with('\n') {
        text.push('\n')
    }
    if text.len() > 32000 {
        let mut start = text.len() - 24000;
        while !text.is_char_boundary(start) {
            start += 1
        }
        text.drain(..start);
    }
    w.set_log_text(text.into());
}
fn start(w: &MainWindow, config: InstallConfig, cancel: Arc<AtomicBool>) {
    let weak = w.as_weak();
    let demo = w.get_demo();
    thread::spawn(move || {
        let logger = weak.clone();
        disk::log_to(move |batch| {
            let _ = logger.upgrade_in_event_loop(move |w| append(&w, &batch));
        });
        let u = weak.clone();
        let cb: ProgressFn = Box::new(move |pct, title, line| {
            let _ = u.upgrade_in_event_loop(move |w| {
                w.set_progress(pct);
                w.set_step_text(title.into());
                append(&w, &line);
            });
        });
        let result = if demo {
            simulate(&cb, &cancel, &config)
        } else {
            do_install(&config, &cb, &cancel)
        };
        let _ = weak.upgrade_in_event_loop(move |win| {
            win.set_success(result.is_ok());
            win.set_notice("".into());
            if let Err(e) = result {
                let reason = e
                    .lines()
                    .find(|line| system::transfer_error(line))
                    .or_else(|| e.lines().find(|line| !line.is_empty()))
                    .unwrap_or_default();
                win.set_notice(reason.chars().take(160).collect::<String>().into());
                append(&win, &e);
                win.set_step_text("已停止".into());
            }
            win.set_page(9);
        });
    });
}
fn simulate(cb: &ProgressFn, cancel: &AtomicBool, cfg: &InstallConfig) -> Result<(), String> {
    for (i, name) in [
        "检查配置",
        "准备分区",
        "安装基础软件",
        "配置账户",
        cfg.software.desktop,
        "验证引导文件",
        "完成",
    ]
    .iter()
    .enumerate()
    {
        thread::sleep(std::time::Duration::from_millis(450));
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消预览".into());
        }
        cb(i as f32 / 6., name.to_string(), format!("预览 · {name}"));
    }
    Ok(())
}
fn do_install(
    config: &InstallConfig,
    progress: &ProgressFn,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let raw_disk = &config.device.name;
    let boot_mode = &config.boot_mode;

    util::preflight(&config.fs_type, boot_mode != "boot").map_err(|e| e.to_string())?;
    if config.use_mirrors {
        system::configure_mirrors().map_err(|e| e.to_string())?;
    }
    progress(0.01, "检查软件包".into(), config.software.summary());
    config
        .software
        .verify_packages()
        .map_err(|e| format!("{e:#}"))?;
    progress(0.02, "检查磁盘".into(), "重新核对目标设备和挂载状态".into());
    let current = efi::get_disk_data().map_err(|e| e.to_string())?;
    if !current.contains(&config.device) {
        return Err("磁盘信息发生变化，请重新选择".into());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("安装已取消".into());
    }
    let (disk_root, disk_efi) = match &config.plan {
        Plan::Partition { root, esp } => {
            disk::create_filesystem(root, &config.fs_type).map_err(|e| e.to_string())?;
            (root.clone(), esp.clone())
        }
        Plan::Add(size) => {
            disk::allocate(raw_disk, *size, &config.fs_type).map_err(|e| e.to_string())?
        }
        Plan::Whole => {
            setup_disk_partitions(raw_disk, boot_mode, &config.fs_type, progress, cancel)?
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("安装已取消".into());
    }

    progress(0.15, "挂载文件系统...".into(), "挂载分区...".into());
    disk::sudo(&["mount", &disk_root, "/mnt"]).map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        if let Some(esp) = disk_efi {
            disk::sudo(&["mount", "--mkdir", &esp, "/mnt/boot"]).map_err(|e| e.to_string())?;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("已停止安装".into());
        }
        progress(
            0.20,
            "安装基础系统...".into(),
            "开始 pacstrap 安装基础系统...".into(),
        );
        system::install_base("/mnt", &config.software.packages).map_err(|e| e.to_string())?;
        system::generate_fstab("/mnt").map_err(|e| e.to_string())?;

        if cancel.load(Ordering::Relaxed) {
            return Err("安装已取消".into());
        }

        if cancel.load(Ordering::Relaxed) {
            return Err("已停止安装".into());
        }
        progress(0.50, "配置系统...".into(), "配置系统区域设置...".into());
        system::write_system_file(
            "/mnt",
            "/etc/locale.gen",
            &format!("{} UTF-8\n", config.software.locale),
        )
        .map_err(|e| e.to_string())?;
        system::chroot(&["locale-gen"]).map_err(|e| e.to_string())?;
        system::write_system_file(
            "/mnt",
            "/etc/locale.conf",
            &format!("LANG={}\n", config.software.locale),
        )
        .map_err(|e| e.to_string())?;
        system::chroot(&[
            "ln",
            "-sf",
            &format!("/usr/share/zoneinfo/{}", config.timezone),
            "/etc/localtime",
        ])
        .map_err(|e| e.to_string())?;
        system::write_system_file("/mnt", "/etc/hostname", &format!("{}\n", config.hostname))
            .map_err(|e| e.to_string())?;
        system::write_system_file(
            "/mnt",
            "/etc/hosts",
            &format!(
                "127.0.0.1   localhost\n::1         localhost\n127.0.1.1   {}.localdomain   {}\n",
                config.hostname, config.hostname
            ),
        )
        .map_err(|e| e.to_string())?;
        system::write_system_file(
            "/mnt",
            "/etc/vconsole.conf",
            &format!("KEYMAP={}\n", config.kb_layout),
        )
        .map_err(|e| e.to_string())?;

        if cancel.load(Ordering::Relaxed) {
            return Err("已停止安装".into());
        }
        progress(0.60, "创建用户...".into(), "创建用户账户...".into());
        system::create_user(&config.username, config.software.shell).map_err(|e| e.to_string())?;
        system::set_passwd("/mnt", &config.username, &config.password)
            .map_err(|e| e.to_string())?;
        system::set_passwd("/mnt", "root", &config.password).map_err(|e| e.to_string())?;
        system::write_system_file("/mnt", "/etc/sudoers.d/wheel", "%wheel ALL=(ALL:ALL) ALL\n")
            .map_err(|e| e.to_string())?;
        system::chroot(&["chmod", "0440", "/etc/sudoers.d/wheel"]).map_err(|e| e.to_string())?;
        if cancel.load(Ordering::Relaxed) {
            return Err("已停止安装".into());
        }
        progress(0.70, "启用系统服务...".into(), "启用系统服务...".into());
        config.software.enable().map_err(|e| e.to_string())?;

        if cancel.load(Ordering::Relaxed) {
            return Err("已停止安装".into());
        }
        progress(0.80, "安装引导程序...".into(), "安装 GRUB...".into());
        let boot_mode = &config.boot_mode;
        if boot_mode == "boot" {
            system::chroot(&["grub-install", "--target=i386-pc", raw_disk])
                .map_err(|e| e.to_string())?;
        } else {
            let target = if boot_mode == "uefi" {
                "--target=x86_64-efi"
            } else {
                "--target=i386-efi"
            };
            system::chroot(&[
                "grub-install",
                target,
                "--efi-directory=/boot",
                "--bootloader-id=GRUB",
            ])
            .map_err(|e| e.to_string())?;
        }
        config
            .software
            .verify_boot()
            .map_err(|e| format!("{e:#}"))?;
        Ok(())
    })();
    if result.is_ok() {
        progress(0.95, "卸载文件系统...".into(), "卸载文件系统...".into());
    } else {
        disk::log("安装中止，正在清理挂载点...\n".into());
    }
    for attempt in 1..=3 {
        let Err(e) = disk::sudo(&["umount", "-R", "/mnt"]) else {
            break;
        };
        let msg = e.to_string();
        if attempt == 3 || !(msg.contains("目标忙") || msg.contains("target is busy")) {
            return Err(format!(
                "{}\n卸载 /mnt 失败，请关闭占用该目录的程序：{e}",
                result.err().unwrap_or_default()
            ));
        }
        disk::log("/mnt 正忙，2 秒后重试卸载...\n".into());
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    result?;

    progress(
        1.0,
        "安装完成！".into(),
        "Arch Linux 安装完成，软件清单保存在 /var/log/installer-packages.txt。".into(),
    );
    Ok(())
}

fn setup_disk_partitions(
    raw_disk: &str,
    boot_mode: &str,
    fs_type: &str,
    progress: &ProgressFn,
    cancel: &AtomicBool,
) -> Result<(String, Option<String>), String> {
    let label_type = if boot_mode.starts_with("uefi") {
        "GPT"
    } else {
        "MBR"
    };
    progress(
        0.05,
        "创建分区表...".into(),
        format!("创建分区表 ({})...", label_type),
    );

    disk::create_label(raw_disk, boot_mode).map_err(|e| e.to_string())?;

    if cancel.load(Ordering::Relaxed) {
        return Err("安装已取消".into());
    }

    if boot_mode == "boot" {
        progress(0.08, "创建分区...".into(), "创建 BIOS 引导分区...".into());
        disk::create_part(raw_disk, "primary", "1MiB", "100%", "ext4", true, 1)
            .map_err(|e| e.to_string())?;
        disk::udevadm_settle().map_err(|e| e.to_string())?;
        let root = efi::get_partition_path(raw_disk, 1);
        progress(
            0.10,
            "格式化...".into(),
            format!("格式化 {} 为 {}...", root, fs_type),
        );
        disk::create_filesystem(&root, fs_type).map_err(|e| e.to_string())?;
        Ok((root, None))
    } else {
        disk::allocate(raw_disk, None, fs_type).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inputs() {
        assert!(account("eve", "pc", "test", "test").is_ok());
        assert!(account("root", "pc", "test", "test").is_err());
        assert!(account("eve", "-pc", "a", "a").is_err());
        assert!(account("eve", "pc", "a", "b").is_err());
    }
}
