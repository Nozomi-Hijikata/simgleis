# Repository rules

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) for new commits. Write the subject in English and start the description with an imperative verb. Keep each commit focused on one change.

```text
<type>[(scope)][!]: <description>
```

- Choose a lowercase type from `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `style` or `revert`.
- A scope is optional. Use a lowercase component name such as `dashboard`, `cli` or `lanes`. Separate words with hyphens.
- Mark breaking changes with `!` before the colon. Describe the migration in the body.
- Use a short subject without a trailing period. Separate any body from the subject with a blank line.

```text
feat(dashboard): add keyboard navigation
fix(lanes): release the helper when a lease expires
perf: skip unchanged simulator frames
docs: explain how to update the CLI
feat(cli)!: rename the lane selector
```

Run `just setup` once per checkout to install the local hooks. The commit-msg hook checks the subject format. Git-generated merge, revert and autosquash subjects are exempt. See [local development](docs/development.md#hooks) for verification commands.
