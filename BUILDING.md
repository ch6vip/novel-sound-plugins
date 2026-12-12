# 插件构建、可选签名与校验文档

## 1. 环境准备

- Rust 工具链与 WASI 目标：
  ```bash
  rustup target add wasm32-wasip1
  ```
- Python 3.10+
- 可选：支持 Ed25519 的 OpenSSL（仅当需要为官方/自有发布者附加 `manifest.sig` 标识时使用；第三方插件不强制签名）。

## 2. 一键构建全部插件与商店索引

在仓库根目录执行：

```bash
python scripts/build_all.py
```

脚本会依次完成：
1. 对 `plugins/<plugin_id>/` 执行 `cargo build --release --target wasm32-wasip1`。
2. 计算产物 `.wasm` 的 SHA-256，写入 `manifest.json`。
3. 打包标准 ZIP 至 `dist/<plugin_id>.zip`（内含 `manifest.json`、`plugin.wasm`，若传入 `--sign-key` 则一并写入 `manifest.sig`）。
4. 计算 ZIP 包 SHA-256 与文件大小，同步更新根目录 `index.json`。

## 3. 可选 Ed25519 签名（身份标识）

生成离线私钥（切勿提交进仓库）：

```bash
openssl genpkey -algorithm ED25519 -out ./publisher-dev.pem
```

构建并附带签名：

```bash
python scripts/build_all.py --sign-key ./publisher-dev.pem
```

客户端安装规则：
- 带官方公钥签名的包显示「官方签名」标识。
- 未签名或第三方签名的包**允许安装**，安装前展示风险提示与权限声明（`httpHosts`、`signedRequestHosts`、`storage`），由用户确认。

## 4. 在客户端安装验证（两条路径）

1. **应用内插件商店**：打开「设置 → 书源插件 → 插件商店」，客户端拉取 `index.json` 与 `revoked.json`，自动校验下载包 SHA-256 后安装。
2. **手动导入 ZIP**：打开「设置 → 书源插件 → 导入 ZIP」，直接选择本地 `dist/<plugin_id>.zip` 安装。
