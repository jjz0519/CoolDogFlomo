# CoolDogFlomo Agent Rules

## Git Auto-Commit
- 每次完成代码修改并验证通过（编译、类型检查或相关测试通过）后，**自动执行 `git add` 和 `git commit`** 提交所有相关变更，无需等待用户额外提醒。
- Commit message 使用清晰简洁的 Conventional Commits 格式（如 `feat:`、`fix:`、`refactor:`、`chore:`、`docs:`）。
- 提交前先检查 `git status`，确保绝不提交任何密钥、凭据文件（如 `secrets.json`、`.env*`、OAuth client secret JSON、token）或本地数据库/临时产物。
- 仅在本地提交（`git commit`）；除非用户明确要求，否则不要自动 `git push`。
