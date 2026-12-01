<!-- Made By MELLOUKI JAMAL -->
# node-setup — Versioning

SemVer `MAJOR.MINOR.PATCH` stored in `VERSION`.

| Change | Prefix | Bump |
|---|---|---|
| New capability | `feat:` | minor |
| Bug fix | `fix:` | patch |
| Hardening / performance | `stability:` / `perf:` | patch |
| Docs, build, CI | `docs:` / `build:` / `ci:` | none |
| Breaking change | `feat!:` | major |

Branches: `main`, `dev`, `feature/*`, `fix/*`, `stability/*`.

Release: update `VERSION` and `CHANGELOG.md`, tag `vX.Y.Z`, CI builds `node-agent` and publishes it with a SHA-256 checksum. The public installer downloads the binary and verifies the checksum before installing it. No automatic deployment to any node.

<!-- Made By MELLOUKI JAMAL -->
