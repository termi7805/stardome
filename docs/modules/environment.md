# The `stardome:environment` module
Reports risky changes in what builds, installs and runs the project. It compares before and after in the same way.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:environment/widened-permission` | A workflow that can write to something new or loses its `permissions`; `chmod 777`, `NOPASSWD` in `sudo`, `cluster-admin` or `*` in Kubernetes | High for `write-all` where there was a limit; low for a new job, `id-token` or `setuid`; medium for the rest |
| `stardome:environment/exposed-workflow` | `pull_request_target`, or a text that a stranger can write inside a command | High if the workflow also downloads the proposed code, or if anyone can start it; medium or low for the rest |
| `stardome:environment/unpinned-version` | An action or image that was pinned to an exact copy and is now a tag | Medium |
| `stardome:environment/weakened-isolation` | A container that runs as administrator, is privileged, sees Docker or the disk of the computer, or loses a limit such as `runAsNonRoot` | High if it is now privileged or sees the whole disk; medium for the rest; lower if the container is new |
| `stardome:environment/exposed-port` | A port that was only visible from the computer and now is from the whole network | Medium |
| `stardome:environment/install-script` | A program that now runs by itself when installing or building; `ignore-scripts` removed | High if it downloads or runs outside code; medium for the rest |
| `stardome:environment/unsafe-download` | A download that does not check the certificate or the signature, or that runs directly (`curl … \| sh`) | High without a secure connection; low if it is only run directly or for SSH; medium for the rest |

In tests, examples and documentation everything is low. Commands are not shown in full, because they may contain keys.

## What `stardome:environment` reads
- **CI:** GitHub Actions in full. In GitLab, CircleCI, Travis, Azure and Jenkins, only the commands.
- **Containers:** Dockerfile, Compose and Kubernetes.
- **Installation:** `package.json`, `composer.json`, `setup.py`, `build.rs`, `.npmrc` and `.yarnrc.yml`. Usual programs such as `husky` or `patch-package` are not reported.
- **Commands:** shell scripts, Git hooks, Makefile, justfile, `sudoers`.

Verification that is removed or whose failure is hidden belongs to [`stardome:traps`](../modules/traps.md).

## What `stardome:environment` misses
- **The program that an install script starts.** It reports that `node setup.js` now runs, not what is inside, nor that `setup.js` changes later.
- **In `setup.py` and `build.rs`,** a second program or address if there was already one.
- **Templates:** Helm and other files that only become YAML once filled in are listed under "Not reviewed" if they cannot be read.
- Terraform, Ansible, Nix, systemd and the settings of cloud services.
- What a reusable workflow, an action or a base image does inside. An image without `USER` is taken as administrator, although its base may have set another one.
- YAML aliases (`*name`) and merges (`<<`): what they bring is not followed.
