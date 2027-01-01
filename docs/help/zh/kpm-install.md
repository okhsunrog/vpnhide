# 安装 KPM 后端

KPM 是完整 Core ZIP 中的内核后端，需要独立的 KernelPatch 运行时。安装
[配套 APK 和 Core](first-install.md)。

## 它需要 KernelPatch 运行时

Core 必须确认运行时适用并完成认证。root 管理器的名称或某个目录的存在本身并不能
证明就绪。Core 不包含也不刷入 KernelPatch engine，运行时部署是独立安装操作。

## 步骤

1. 确认内核和运行时受支持且已就绪。
2. 安装完整 Core ZIP 和配套 APK。
3. 仅在 Core 请求且 trusted-token 访问不可用时提供 SuperKey。
4. 按要求重启、解锁并查看 Core 结果。

Core 负责加载和配置 KPM。不要提取并手动加载内部 payload，也不要在 Core 旁另装
独立 VPN Hide KPM ZIP。

## SuperKey 存储

启动其他后端之前，Core 会检查哪些 KPM 正在运行。APatch 有时会响应状态请求，
但拒绝读取列表，此时即使在自动模式下也可能无法启动 kmod。若应用提示无法
读取列表，请检查**设置 → 安全 → APatch/FolkPatch SuperKey**。若仍失败，
请收集报告，切勿附上密钥。

认证需要 APatch/FolkPatch SuperKey 时，使用**设置 → 安全**。保存的副本仅供 root
访问；清除操作移除该副本。不要把密钥加入报告。见
[安全与隐私](security-and-privacy.md#保存的密钥)。

## 受支持的内核

支持取决于经过验证的内核布局和实际运行时，而不只是版本标签。兼容性未知时会保持
未验证。Core 根据设备判断适用性，不会假定所有非 GKI 内核都能工作。

## 为什么某些内核上显示 10 个钩子

已安装钩子的数量表示配置情况，不等于完整诊断覆盖。不同内核提供的路径不同。
即使部分钩子已安装，缺失或未验证的必需检查仍会显示。

## 如果已安装但未生效

如果 Core 检测到内核支持 KPM 却找不到 `kpatch`，请在 root 管理器中检查
KPatch-Next 模块是否已安装并启用。删除旧版 VPN Hide 模块时请保留 KPatch-Next。
Core 已包含 VPN Hide KPM。仅凭此提示无法判断是否需要重新修补内核。

检查运行时认证、内核适用性及 Core 的等待/错误状态。重复安装相同 payload 无法修复
不受支持的偏移。见[模块未生效](module-not-active.md)或[收集报告](collect-report.md)。

## 下载并安装 KPatch-Next-Module

Core 已包含 KPM，KernelPatch 运行环境需要单独安装。请查看[外部项目说明](https://github.com/KernelSU-Next/KPatch-Next-Module)
了解兼容情况。重新安装 Core 无法补上缺失的内核支持。如果尚不确定，请在更改系统前
[收集报告](collect-report.md)。不要在报告中包含 SuperKey。
