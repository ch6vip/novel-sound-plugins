# novel-sound-plugins

什锦铺（`fqapp`）官方与社区书源插件分发仓库。

## 仓库结构

```text
novel-sound-plugins/
├── plugins/
│   └── <plugin_id>/
│       ├── Cargo.toml
│       ├── src/lib.rs
│       └── manifest.template.json
├── dist/
│   └── <plugin_id>.zip          # CI 自动构建的插件分发包
├── scripts/
│   └── build_all.py             # 编译 wasm、打包 ZIP、计算 SHA-256 并更新 index.json
├── index.json                   # 插件商店索引
├── revoked.json                 # 吊销名单（客户端拉取后自动禁用并提示用户）
└── .github/workflows/
    └── build-plugins.yml        # push/PR 自动构建与校验
```

## 提交与审核规则

1. **目录与 ID**：每个插件独立放在 `plugins/<plugin_id>/`，`<plugin_id>` 需符合 `^[a-z0-9][a-z0-9._-]{2,63}$`。
2. **源码可复现**：仅接受源码 PR，不接受直接提交闭源 `.wasm` 或手工打包的 `.zip`；所有产物由 GitHub Actions 从源码编译并写入 `dist/` 与 `index.json`。
3. **权限最小化**：必须在 `manifest.template.json` 中如实声明 `permissions.httpHosts` 与 `permissions.signedRequestHosts`（代签域名仅允许精确主机名，禁止通配符）。
4. **信任标记口径**：
   - `official`（官方）：维护者审核源码并由本仓库 CI 构建，**仅代表出品与审校标识**，不绕过沙箱与域名白名单。
   - `community`（社区）：社区提交并经基本安全检查，客户端安装时照常展示第三方风险警告与核心代签高亮提示。
5. **吊销机制**：若已发布插件存在恶意行为、滥用代签或严重故障，维护者将其 `id` 写入 `revoked.json`，客户端拉取后自动禁用并向用户展示吊销原因。
