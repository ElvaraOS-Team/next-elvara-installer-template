# Elvara 通用 Arch Linux 安装器

这是独立的 Rust + Slint 模板。默认使用 Linux、Bash、NetworkManager 和 GRUB，安装纯命令行 Arch Linux。可按需选择桌面、系统服务、语言及软件包。无需 Shorin 子模块或 Python 运行环境。

## 获取与预览

在 GitHub Actions 中手动运行 Build generic Arch installer，下载并解压 x86_64 产物。在 Arch 终端执行以下命令。

    sha256sum -c SHA256SUMS
    tar -xzf arch-installer.tar.gz
    ./ElvaraInstaller --preview
    ./ElvaraInstaller --preview --cli

源码预览可用 cargo run --locked -- --preview。Windows 始终使用模拟磁盘和示例索引。正式安装仅支持 Linux。无图形会话时自动进入 CLI，亦可传入 --cli 或 --tty。

## 软件选择

- 在系统组件页选择内核、桌面、用户 Shell 和语言。SSH、蓝牙、打印和 iwd 按需开启。仅手动加入 openssh 不会启用远程登录。
- 软件组可以多次添加。在附加包清单里删除不需要的包，或粘贴自己的包名。支持空格、逗号和换行，重复项自动合并。
- 搜索读取本机 pacman -Slq，最多展示 100 条。没有同步索引时使用示例列表。可手填仓库中的其他包，不接受 AUR、URL 或命令行参数。
- 确认页的完整清单显示显式安装目标。依赖由 pacman 解析。安装后可查看 /var/log/installer-packages.txt。
- custom/packages.txt 定义基础包，src/custom.rs 定义组件和软件组。它们会编译进程序，变更后需重新构建。

## 安装前

请先在虚拟机测试。真实安装会格式化选定分区或清空整盘，停止操作不能恢复已写入的数据。使用具备非交互 sudo 权限的 Arch Live 环境，确保 /mnt 空闲、网络可用，并安装 arch-install-scripts、parted、dosfstools、curl、NetworkManager、systemd 及所选文件系统工具。CLI 通过 systemd-ask-password 输入密码。真实安装不带 --preview。

国内镜像选项会调整 Live 环境镜像列表。软件包同步及依赖检查在写盘前进行，下载和安装仍需互联网。硬件专用驱动请按设备自行添加。
