# Changelog

## [Unreleased]

## [0.1.0-alpha.3] - 2026-12-11

### 变更

- 新增 `maintain` 子命令：按契约 `assets[].path` 对账资产目录，报缺失 / 未登记 / 空目录三类差异；默认只对账，`--apply` 建目录、`--prune-empty` 清空目录，支持 `--json`
- 契约的 `AssetConfig` 补齐 `title` / `category` / `path` / `description` 四个字段（此前 `path` 被解析后丢弃，`maintain` 无从对账）
- 新增 `oss` 子命令（list / ls / url），复用 Provider 的只读接口管理 OSS 对象存储
- 版本收敛到 `Cargo.toml` 一处：`version` 命令的版本与阶段都由 `CARGO_PKG_VERSION` 读出，不再与 tag 脱钩
- 新增 `release-cli.yml`：推送 `cli/*` tag 时校验版本、跑 fmt/test/clippy、构建五平台二进制并上传 GitHub Release

### 命令

- `maintain` — 按契约对账资产目录（默认只对账，`--apply` 落盘，`--prune-empty` 清空目录，`--json` 结构化输出）

## [0.1.0-alpha.2] - 2026-07-30

### 变更

- Rust 全量重写（替换 Python）
- 新增 `validate` 子命令（ATOMIC / SCOPED 声明式策略验证）
- 新增 JSON 输出支持（`--json` 标志）
- 56 个自动化测试（31 单元 + 25 集成）

### 命令

- `run` — 归档工作流（dry-run / 回滚 / 空目录清理）
- `scan` — 目录资产扫描
- `validate` — 声明式策略验证
- `config` — 契约配置查看
- `version` — 版本信息

## [0.1.0-alpha.1] - 2026-04-28

### 变更

- CLI 重构，支持 alpha 预发布阶段
- `version` 命令支持预发布阶段标识

## [0.0.1] - 2026-04-17

### 变更

- 初始版本（Python）
- 基础归档工作流
- 契约驱动配置
