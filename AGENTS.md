# CoolDogFlomo Agent Rules

## Git Auto-Commit
- 每次完成代码修改并验证通过（编译、类型检查或相关测试通过）后，**自动执行 `git add` 和 `git commit`** 提交所有相关变更，无需等待用户额外提醒。
- Commit message 使用清晰简洁的 Conventional Commits 格式（如 `feat:`、`fix:`、`refactor:`、`chore:`、`docs:`）。
- 提交前先检查 `git status`，确保绝不提交任何密钥、凭据文件（如 `secrets.json`、`.env*`、OAuth client secret JSON、token）或本地数据库/临时产物。
- 仅在本地提交（`git commit`）；除非用户明确要求，否则不要自动 `git push`。

## Auto-Package After Commit
- 每次完成桌面端相关代码修改并执行 `git commit` 后，**自动执行桌面端打包**（`pnpm --dir apps/desktop tauri build`），无需等待用户额外提醒。
- 打包完成后，在回复中给出最新产物的路径（如 `cooldog-flomo-desktop.exe` 及 NSIS/MSI 安装包），方便用户直接查看或安装成品。
- 若仅修改纯文档/规则且未涉及代码变更（本次规则新增本身除外，或用户明确要求打包时），无需重复打包。
