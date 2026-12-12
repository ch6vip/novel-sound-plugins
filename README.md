# novel-sound-plugins

什锦铺（`novel-sound` / `fqapp`）官方与社区 ZIP 书源插件分发仓库。

## 已开源官方示例插件（覆盖五类媒体）

| 插件 ID | 名称 | 覆盖能力 | 说明 |
| --- | --- | --- | --- |
| `org.fqapp.novel_official` | 官方全媒体书源 | `home`, `search`, `categories`, `rankings`, `detail`, `chapters`, `content`, `bookReviews`, `audio`, `drama`, `motion_comic`, `comic` | 完整参考实现：覆盖小说/听书/短剧/漫剧/漫画五类频道与全链阅读 |
| `org.fqapp.audio_official` | 官方听书书源 | `home`, `audio`, `detail`, `chapters` | 听书专精示例（`tab_type=5`） |
| `org.fqapp.short_drama_discover` | 短剧题材发现 | `discover`, `drama` | 短剧 8 维题材发现示例（未声明搜索/榜单/评论，可用于验证能力降级） |
| `org.fqapp.motion_comic_official` | 官方漫剧书源 | `home`, `motion_comic`, `detail` | 漫剧专精示例（`tab_type=24`） |
| `org.fqapp.comic_official` | 官方漫画书源 | `home`, `comic`, `detail`, `chapters` | 漫画专精示例（`tab_type=9`） |

## 信任与签名规则（去强制签名）

- **第三方插件警告后可装**：不强制要求 Ed25519 签名。未签名 ZIP 手动导入或经商店安装时，客户端会展示第三方风险警告、权限清单与核心代签高亮提示，用户确认后即可安装。
- **官方签名仅作身份标识**：官方插件可附带 `manifest.sig`（Ed25519 签名）与 `publisher` 字段，客户端展示「官方签名」徽章，但不绕过 `wasmi` 沙箱、域名白名单或限频。
- **存储与会话隔离**：宿主按 `(plugin_id, publisher)` 命名空间隔离私有 KV 与会话，绝不接触宿主真实账号登录态。

## 本地构建与打包

完整构建、签名与验证说明见 [`BUILDING.md`](BUILDING.md)。快速构建全部插件并更新 `index.json`：

```bash
rustup target add wasm32-wasip1
python scripts/build_all.py
```
