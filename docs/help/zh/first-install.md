# 首次安装

安装**同一发布/构建**的 VPN Hide APK 和**一个完整 Core ZIP**。Core 包含原生候选
实现和 Ports。Java/Apps 覆盖还需要 LSPosed 或兼容实现。先看
[要求与兼容性](requirements.md)。

**优先使用兼容的内核后端。** Zygisk 钩子运行在应用进程内；银行、反欺诈及其他受保护应用
可能检测到提供程序或注入代码并拒绝运行。Zygisk 是覆盖较少的后备方案，不是推荐的起点。
内核后端也不保证不可检测，更不会隐藏已安装的 Zygisk 提供程序或 root。
直接系统调用可以绕过 libc 钩子。

## 步骤

1. **安装应用**，使用配套发布中的 APK。
2. 点按**安装 Core**。如果需要选择，请指定正在使用的 Root 管理器。在管理器中确认安装，
   并保持 Core 启用。默认方式无需向 VPN Hide 授予 Root 权限。
   如需直接安装，请点按按钮上方的安装方式，选择**使用 Root 权限直接安装**，
   在管理器中向 VPN Hide 授予 Root 权限，然后点按**使用 Root 安装 Core**。
   也可以从发布页面下载完整的
   `vpnhide-core.zip`，然后在管理器的模块页面手动安装。
3. **由 Core 自动选择 Native。**通用 ZIP 已包含 payload。见[后端选择](choosing-native.md)
   和[KPM 要求](kpm-install.md)。
4. 在 LSPosed / Vector 中**启用 Java 层**，将 **System Framework** 加入 VPN Hide 作用域。
5. **Ports 可选：**之后给应用分配该角色；它已包含在 Core 中。
6. **重启并解锁**设备。

VPN Hide 可以将 Core 发送到 KernelSU、KernelSU Next、KowSU、SukiSU-Nova、BakaSU、
Magisk（31.1 及以上版本）、APatch 和 FolkPatch。如果管理器打开后没有显示安装
确认提示，请检查它是否正在管理本机的 Root 权限。你也可以在管理器的**模块**
页面手动打开 ZIP。请在管理器提示安装成功后再重启设备。

升级时，在替代安装准备并验证完成前保留配置和可用安装。旧的独立模块按 Core 的迁移
提示处理。

## 确认是否生效

打开仪表盘，查看 Core 就绪状态和保留的诊断结果。它们不依赖外部 VPN 是否开启，
也不依赖此 APK 是否包含在 VPN 的分流列表中。等待、失败或不完整的证据都不是保护
成功的结果。之后按[第一个应用](first-setup.md)选择角色并点击**保存**。

## 官方下载

从[项目发布页](https://github.com/okhsunrog/vpnhide/releases)或提供给你的同一构建中获取
配套 APK 和完整 `vpnhide-core.zip`。仅含 daemon 的 base 归档是内部构建输入，不是完整
安装包。
