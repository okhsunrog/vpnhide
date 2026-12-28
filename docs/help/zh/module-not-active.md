# 模块已安装但未生效

## 手机已经重启，Java 仍提示需要重启

即使 Java 层未启动，Core 和 KPM 也可能正常工作。

1. 在 root 管理器中确认已启用 LSPosed 或 Vector。如果所用的版本依赖 Zygisk，
   请同时检查内置 Zygisk 或外部 Zygisk 提供程序是否已启用。
   即使 VPN Hide 使用内核后端，也需要满足这一条件。
2. 在 LSPosed 或 Vector 中启用 VPN Hide，并将 **System Framework** 加入其作用域。
3. 如果更改了设置，请重启并解锁设备。如果这些选项都已启用，但 Java 仍未生效，
   请[收集报告](collect-report.md)。

## 常见原因

- **Core 缺失或不兼容：**安装完整 Core ZIP 和配套 APK。
- 安装或更新模块后，如果系统提示需要重启，请重启设备。
- **KernelPatch 不可用或认证失败：**见[KPM 要求](kpm-install.md)。
- **旧独立模块或自行加载的后端：**按迁移提示操作；移除旧安装前保留配置并验证替代安装。
- **payload 缺失或损坏：**使用完整配套 Core 安装器。
- **内核不支持或检查不完整：**猜测 GKI 版本、重装独立后端 ZIP 或开启外部 VPN 都无法解决。

Core 中的候选实现本来就应一起存在，仅有这些文件不会构成冲突。
问题仍存在时，[收集报告](collect-report.md)。
