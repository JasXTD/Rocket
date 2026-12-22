<p align="center">
  <img src="docs/images/rocket-logo.png" alt="Rocket logo" width="160" height="160">
</p>

<h1 align="center">Rocket</h1>

<p align="center">
  <a href="https://apps.microsoft.com/store/detail/9N8DMN87HF0S?cid=DevShareMCLPCS">
    <img src="https://get.microsoft.com/images/en-us%20dark.svg" alt="Get GitRocket from the Microsoft Store" width="200">
  </a>
</p>

<p align="center">
  <strong>A native Git client built in Rust.</strong><br>
  An open-source alternative to Fork and GitKraken for Windows, Linux and macOS.
</p>

<p align="center">
  <a href="https://jasxtd.github.io/Rocket/">Website</a> ·
  <a href="#features">Features</a> ·
  <a href="#platforms">Platforms</a> ·
  <a href="#command-line-interface">CLI</a> ·
  <a href="#build-and-run">Build and run</a> ·
  <a href="#comparison">Comparison</a> ·
  <a href="#contributing">Contributing</a> ·
  <a href="docs/wiki/Home.md">Wiki</a> ·
  <a href="crates/rocket-ui/src/guide.md">User guide</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/media/hero-light.webp">
    <img src="docs/media/hero-dark.webp" width="960" alt="The Changes page in Clay, Rocket's default theme: staged and unstaged files, a commit message, and a diff with a checkbox on each changed line.">
  </picture>
</p>

Rocket puts everyday Git work and the advanced history tools in one native desktop app.
Open repositories in tabs, stage changes down to single lines, manage branches and remotes,
and resolve conflicts without leaving the window. The desktop app and the [CLI](CLI.md)
share one Rust backend that runs Git itself, so your repositories, credentials and SSH
setup stay as they are.

**New to Rocket?** Follow the [first-commit walkthrough](docs/wiki/Getting-started.md) or
open **Help → Setup Guide** in the app. **Ctrl+K** opens the command palette and **F1** the
guide.

> [!NOTE]
> [Download the latest portable release](https://github.com/JasXTD/Rocket/releases/latest)
> Windows x64, Linux x64 (glibc 2.43+) and macOS 15+ previews for Apple Silicon and Intel.
> The Mac preview is not Developer-ID-signed or notarized.
> Pick your package on the [download page](https://jasxtd.github.io/Rocket/get.html), or
> [build from source](#build-and-run).

**New in 0.92.13** — Reopen recent commit diffs without waiting for Git again.
If a diff stalls, Rocket offers **Retry** after 15 seconds. You can also click
**Stop** at any time during the read.

This update protects unselected files during staging, rechecks **Commit & Push**
before sending changes, and refreshes tabs after interrupted fetches. It also
fixes Windows cloning, terminal redraws and GitHub release drafts.
[See all changes in 0.92.13](docs/releases/0.92.13.md)

## Features

**Changes and review**

- Stage files, hunks or single lines; drag between Staged and Unstaged.
- Unified or side-by-side diffs with syntax and word highlights, search and an overview strip.
- Revisit recent text diffs in the same tab. Press **F5** to refresh the repository and read the selected diff again.
- Image compare with overlay, swipe and pixel differences.
- **Compare** branches, tags, commits, the staging area or the working tree.
- **Commit & Push**, commit-message spell check, and a **Summary** page with the next step.
- Restore or discard files and selected lines, with recovery copies.
- Commit details, **File history** and blame in their own windows.
- External editor, diff and merge tool profiles.

**History and branches**

- Commit graph across branches, file renames, and **Files** at any commit.
- Find code with `git log -S` / `-G` and **Search in files** (`git grep`).
- Create, switch, rename and clean up branches; **Save, switch & restore** keeps uncommitted work.
- Merge, rebase and interactive rebase (reorder, reword, edit, squash, fixup, drop), previewed first.
- Cherry-pick, revert, amend and **conflict prediction**.
- Reflog recovery, **Undo Last Commit**, and manual or automatic **bisect**.
- **Git Flow** feature, release and hotfix branches.
- Tags, commit signing and signature checks, and **issue links** to Jira, Redmine or any tracker.
- **Speed up history** writes Git's commit-graph index on request, so
  History orders a large repository's commits several times faster; it can stay current
  after each fetch. Long file and branch lists draw only the rows on screen.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/media/history-light.webp">
    <img src="docs/media/history-dark.webp" width="760" alt="The Commits page with a branch graph across five branches, merges, and branch and remote labels.">
  </picture>
</p>

**Map and Insights**

- [**Repository map**](docs/wiki/Repository-map.md) reads a pinned snapshot: **Code** draws
  Cargo packages and the folder tree, **History** the branches and merges, and **People**
  who changed which folders. In Code, choose **Mermaid** to preview the current
  diagram live. **Export** lets you copy or save the Mermaid text.
- **Map → Code → Modules** shows dependencies within a package. Select a module and choose
  **Go to reference** to open the matching line in the selected commit.
  [Examples by language](docs/wiki/Repository-map.md#modules)
- [**Insights**](docs/Insights.md) replaces Statistics: commit activity, a
  file treemap and pull request numbers from your hosting account, with weekly trends
  against the previous period, waiting review requests, time to first review, saved views
  per repository and reviewed CSV/JSON export.

**Conflicts and recovery**

- A three-column conflict editor (Ours, Result, Theirs) with linked scrolling.
- Stashes with partial apply; import and export patches and commit series.
- Continue, Skip or Abort for paused operations, and recovery data before anything is replaced.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/media/conflict-light.webp">
    <img src="docs/media/conflict-dark.webp" width="880" alt="The three-column conflict editor with Ours, Result and Theirs, and two conflicts numbered and linked across the columns.">
  </picture>
</p>

**Remotes and hosting**

- Clone (HTTPS, SSH or local), manage remotes, and fetch in the background.
- Pull (fast-forward, merge or rebase) and reviewed push, force-with-lease and atomic
  multi-branch push.
- Remote tags, remote branch deletion and prune.
- **Publish to GitHub** from a local repository.
- Pull requests, issues and reviews on GitHub, GitHub Enterprise Server, GitLab, Bitbucket,
  Azure DevOps, Gitea and Forgejo, which Codeberg runs ([what each supports](HOSTING.md)).
- Inline review drafts with revision checks before submission, and reviewed discussion
  replies and resolution; GitLab server-side search for merge requests and issues.
  Non-GitHub adapters are tested with mock APIs.
- CI marks on commits and branches, an **Actions** page and **Re-run failed jobs**.
- On GitHub.com, [run a workflow or manage releases](HOSTING.md#run-workflows-and-manage-releases-on-githubcom).
  Create a draft, generate notes, verify uploads and review the release before publishing.
- **SSH keys**: find, create, unlock and assign per repository, plus Direct key mode without
  ssh-agent.

**Many repositories**

- Tabs, automatic refresh, and a **Repository manager** with folders and nested workspaces.
- **Scan folder**, every repository's status at a glance, **Fetch all** and **Pull all**.
- **Explore**: search GitHub, GitLab or Gitea, or paste an address, preview read-only, then
  Keep or Discard.
- Worktrees (move, repair, prune), submodules, Git LFS (objects, tracking rules, locks) and
  ignore rules.

**Agents**

- Run parallel Claude Code, Codex or custom executable sessions, each in its own worktree
  and terminal, after a review of the base commit, program and arguments. Stop, restart
  and safe cleanup; saved sessions never start by themselves. [Session guide](docs/Agents.md).
- A **GitHub Copilot CLI** preset; sessions grouped by what needs you, with
  an attention badge when an agent asks for permission or finishes a turn; **Resume
  conversation** reopens the exact conversation; and **Integrate** compares an agent's
  committed work and merges it through Rocket's usual merge review.
- Uses your installed tools and existing logins; worktrees separate files, not permissions.

**AI, only when you ask**

- **AI drafts** for commit messages, **AI review** of a branch diff and **AI resolve** for
  conflicts.
- Runs Claude Code or Codex on your computer, or a connected MCP agent. No AI API key is
  stored, and you see what's sent first.

**Extensions**

- Sandboxed Lua packages with native panels, forms, tables, and commands in menus and the
  palette.
- Reviewed install; an extension can't run Git or shell commands, read your files or see your
  tokens.
- An offline **Lua playground**, developer tools and the [extension API](INTEGRATIONS.md).
- **Jira** and **PlayGround** ship with Rocket, switched off.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/media/lua-light.webp">
    <img src="docs/media/lua-dark.webp" width="880" alt="The Lua playground: a short script on the left, and on the right the release checklist panel it draws, with a table, a progress bar and a button.">
  </picture>
</p>

**Safety**

- **Secret protection** and **Guard AI API keys** block recognized secrets in commits and
  pushes, including AWS access keys, JSON Web Key private keys, OAuth client secrets
  and Amazon Bedrock API keys.
- **Dependency advisories**: offline OSV scans, with an optional check before push.
- Reviews before writes, Stop on running operations, and recovery data for destructive steps.

**Everything else**

- Themes: Clay (the default), Ocean, Dark, Light, System and Custom.
- **11 interface languages** with automatic system-language detection and a
  saved language choice in Preferences.
- **Command palette**, task-grouped menus, custom commands, and shortcuts and mouse gestures
  with two bindings each.
- An integrated terminal with your choice of shell.
- **Setup Guide** and a built-in guide (F1).
- Activity history, a diagnostics viewer, **Repository benchmark**, local crash reports and
  storage locations.
- Choice of Git program (bundled, installed or custom), and commit identity globally or per
  repository.
- Standalone builds update from [GitHub Releases](https://github.com/JasXTD/Rocket/releases),
  with the previous version kept. Microsoft Store installations use Windows-managed updates.
- A JSON [CLI](CLI.md) for Git, hosting and reviewed composed workflows, plus a
  localhost [MCP service](tools/README.md#localhost-mcp) for UI automation.

### Languages

Rocket supports **English, German, Swiss German, French, Swedish, Russian,
Ukrainian, Arabic, Simplified Chinese, Japanese and Korean**. On first launch,
Rocket uses the first supported system language or defaults to English.
Choose a language by its native name in **Preferences → General → Languages**.
The interface changes immediately and remembers your choice on restart.

Repository names, paths, commit messages and other user content keep their
original text. The interface language is independent of the AI draft language.

## Platforms

| Platform | Status |
| --- | --- |
| Windows x64 | Main platform, tested mostly on Windows 10. A portable ZIP with a verified Git for Windows runtime, Git Credential Manager and Git LFS bundled; runs without installation or administrator access. |
| Linux x86_64 | Supported under X11 or Wayland; the portable package requires glibc 2.43+. Uses your system Git. Everyday Git work, the terminal, SSH, hosting, Lua extensions and app updates work. |
| macOS 15+ on Apple Silicon or Intel | Preview, not yet notarized. Native menus, Keychain, system spelling, automatic refresh, a zsh terminal and Lua extensions. Uses your installed Git. |

See [Current limits](#current-limits) for what still differs between platforms.

On Windows, install **GitRocket** from the
[Microsoft Store](https://apps.microsoft.com/store/detail/9N8DMN87HF0S?cid=DevShareMCLPCS),
or download the optional portable ZIP from
[GitHub Releases](https://github.com/JasXTD/Rocket/releases/latest).
Starting with 0.92.9, Microsoft Store is the Windows installer channel.
Store updates preserve your separate Store profile. Uninstalling the Store app
removes its settings, drafts and recovery files. External repositories and
existing SSH keys stay in place.
See [Windows MSIX](docs/Windows-MSIX.md) for storage and uninstall behavior.

## Command-line interface

The portable packages include **`rocket-cli`** (`rocket-cli.exe` on Windows). It runs
without the desktop app and shares Rocket's Rust backend, Git helper, protection checks
and repository write coordination. Use `--json` for structured results, errors and
recovery details in scripts.

Commands cover repository inspection, staging and commits, branches, fetch/pull/push,
hosting PRs and reviews, and selected recovery workflows. The CLI covers a subset of
the desktop; see the [command reference and examples](CLI.md) for supported operations,
preview requirements, exit codes and cancellation.

The CLI also supports [GitHub Actions and releases](CLI.md#github-actions-and-releases)
with a separate preview and confirmation for each change.

## Build and run

The build scripts bind Rocket to its Lua worker by hash, so extensions work. Plain
`cargo build` also compiles, but turns Lua off.

**Windows** needs the Rust MSVC toolchain and the Microsoft C++ build tools:

```powershell
.\tools\Build-Local.ps1
.\target\release\rocket.exe
```

Add `-Offline` when the locked dependencies are cached, or `-Profile debug` for a debug
build. When moving a build, keep everything beside `rocket.exe` together: the CLI, the
terminal, rebase and Lua helpers, `conpty/` and the bundled `git/`.

**Linux** needs Rust 1.95+, a C compiler and a supported Git. Linux and macOS
accept Git 2.56.1 or newer and patched releases in the 2.50–2.55 series.
See the [minimum for each Git branch](SECURITY.md#git-version-requirements).

```bash
tools/build-local.sh
./target/release/rocket
```

`tools/package-release.sh` turns that build into a portable folder and its update archive.

<details>
<summary>Optional Linux system pieces</summary>

- Remembered tokens and passphrases: libsecret and an unlocked keyring such as GNOME Keyring.
- Hosting and extension web requests: the system's root-owned `/usr/bin/curl`.
- Spell checking: a Hunspell dictionary such as `hunspell-en-us`.
- Git LFS: version 3.8.1 or later beside Git.
- Dependency checks: OSV-Scanner 2.7.0.
- Lua extensions: Landlock (Linux 5.13+, switched on as in Ubuntu).

Settings and logs live in `$XDG_STATE_HOME/rocket` (`~/.local/state/rocket`), which must be a
private folder you own. Rocket refuses to run as root.

</details>

**macOS** needs Rust 1.99.1, the Xcode command-line tools, Node.js and a supported Git.

```bash
bash tools/build-macos.sh
```

This makes `Rocket.app` and a ZIP under `target/macos-stage1`. For Lua extensions, build the
helper with `tools/macos/build-lua-helper.sh` first and pass it as `ROCKET_MACOS_LUA_APP`
(see [Mac Lua](docs/MacOS-lua-wasm.md)). The [macOS port notes](docs/MacOS-port.md) cover
the rest.

## Comparison

| | **Rocket** | [**Fork**](https://git-fork.com/) | [**GitKraken Desktop**](https://www.gitkraken.com/git-client) | [**Lazygit**](https://github.com/jesseduffield/lazygit) |
| :-- | :-: | :-: | :-: | :-: |
| **Platforms** | | | | |
| Windows | ✅ x64 | ✅ | ✅ | ✅ |
| macOS | Preview, Apple Silicon and Intel | ✅ | ✅ | ✅ |
| Linux | ✅ x86_64 | — | ✅ | ✅ |
| Interface | Native Rust desktop + CLI | Desktop | Desktop + companion CLI | Terminal UI |
| **Everyday Git** | | | | |
| Stage hunks and single lines | ✅ | ✅ | ✅ | ✅ |
| Interactive rebase | ✅ visual | ✅ visual | ✅ visual | ✅ keyboard |
| Built-in conflict editor | ✅ three columns | ✅ | ✅ | ✅ hunk picker |
| Linked worktrees | ✅ | ✅ | ✅ | ✅ |
| Many repositories | ✅ folder scan, workspaces, Fetch all, Pull all | ✅ workspaces | ✅ workspaces | Recent-repo switcher |
| **AI** | | | | |
| Commit messages | ✅ Claude Code, Codex | ✅ external AI agents | 💲 GitKraken AI | — |
| Code review | ✅ branch reviews | ✅ external AI agents | GitKraken.dev (browser) | — |
| Conflict resolution | ✅ reviewed suggestions | — | 💲 preview | — |
| Parallel coding agents | ✅ Claude Code, Codex, Copilot CLI or a custom command, a worktree and terminal each; live status and resume | — | ✅ six agent CLIs, a worktree each, live status for four; 💲 for private repos | — |
| **Hosting** | | | | |
| Pull requests | ✅ list, create, inline review, merge | ✅ list, create | ✅ list/create; GitHub review/merge | GitHub PR indicators; create/open in browser |
| CI status | ✅ commits, branches and PR heads; rerun where supported | — | ✅ on pull requests | — |
| Pull request metrics | ✅ opened/merged trends, merge time, time to first review | — | 💲 GitKraken Insights, in the browser | — |
| **Understanding a repository** | | | | |
| Activity statistics | ✅ timeline, contributors, weekday/hour, file treemap | ✅ statistics, activity treemap | — | — |
| Code and repository map | ✅ packages, folders, branches and people; modules in Rust, JS/TS, Python, Go, Java/Kotlin, C/C++, Objective-C/Objective-C++, C#, Lua, PowerShell and Bash; GitHub Actions dependencies and HTML/CSS assets | — | Codemaps, early access only | — |
| **Safety** | | | | |
| Built-in secret check before commit and push | ✅ tokens, private keys, credentials, AI API keys | — | — | — |
| Dependency advisories | ✅ offline OSV scan, optional check before push | — | — | — |
| **Extras** | | | | |
| Interface languages | ✅ 11 languages | — | — | ✅ English and 8 more, set in config |
| Command-line interface | ✅ [`rocket-cli`](CLI.md), JSON output | [Open desktop from CLI](https://git-fork.com/blog/posts/fork-1.0.67/) | ✅ companion [`gk`, JSON output](https://help.gitkraken.com/cli/gk-cli-json-output/) | Interactive terminal UI |
| Custom commands | ✅ contextual commands, input forms, JSON import/export | ✅ contextual commands and input forms | Agent launch/setup commands | ✅ YAML configuration and prompts |
| Sandboxed UI extensions | ✅ Lua with native panels | — | — | — |
| Price | Free | $59.99 once, free evaluation | Free for local and public repos, paid plans | Free |
| License | [MIT](LICENSE-MIT) / [Apache-2.0](LICENSE-APACHE) | Commercial | Commercial | MIT |

✅ supported as described · 💲 paid plan · — not documented in the sources checked

Updated for **Rocket 0.92.5 on 2026-11-16**. This
compares documented capabilities, not speed, maturity or identical coverage. Features
vary by platform, host and plan; AI providers may require a separate subscription. See
[Platforms](#platforms) for Rocket's package requirements and preview status.

GitKraken Insights is a separate product used at gitkraken.dev; GitKraken's pricing
lists it with the Business plan. A secret scanner you install as a Git hook is a separate
option; GitKraken documents its [hook support](https://help.gitkraken.com/gitkraken-desktop/githooks/).
Rocket's map reads committed files on your computer and compiles nothing.

Rocket's [hosting matrix](HOSTING.md) describes merge methods and review limits by
provider. PR checks use the PR's head commit; Bitbucket Server/Data Center CI is not
supported. Non-GitHub adapters have mock-API coverage, not live-account acceptance.
[Custom commands](crates/rocket-ui/src/guide.md#custom-commands) are separate from Lua
extensions. Lazygit's GitHub PR indicators require the separate `gh` tool and sign-in.

Official comparison sources:

- **Fork:** [features and price](https://git-fork.com/),
  [Windows release notes](https://git-fork.com/releasenoteswin) and
  [macOS release notes](https://git-fork.com/releasenotes).
- **GitKraken:** [PRs and CI status](https://help.gitkraken.com/gitkraken-desktop/pull-requests/),
  [AI](https://help.gitkraken.com/gitkraken-desktop/gkd-gitkraken-ai/),
  [custom agent commands](https://help.gitkraken.com/gitkraken-desktop/preferences/),
  [coding agents](https://help.gitkraken.com/gitkraken-desktop/agents/),
  [Insights PR metrics](https://help.gitkraken.com/gk-insights/gk-insights-pr-metrics/),
  [Codemaps](https://www.gitkraken.com/features/code-dependency-mapping),
  [security controls](https://www.gitkraken.com/features/security-controls) and
  [pricing](https://www.gitkraken.com/pricing).
- **Lazygit:** [features](https://github.com/jesseduffield/lazygit),
  [custom commands](https://github.com/jesseduffield/lazygit/blob/master/docs/Custom_Command_Keybindings.md)
  and [interface language](https://github.com/jesseduffield/lazygit/blob/master/docs/Config.md).

## Current limits

- **macOS:** the downloadable preview is ad-hoc signed, without a Developer ID or
  notarization; in-app updates refuse to install it. Apple Silicon and Intel builds
  are tested on native GitHub runners; physical Mac acceptance remains pending.
- **Linux:** Lua needs x86_64 with Landlock. Steps that must never overwrite a file need a
  local filesystem such as ext4, XFS or Btrfs (NFS, some FUSE mounts and WSL's `/mnt` are
  refused). Most MCP acceptance runners and the non-GitHub hosting tests still run on Windows.
- **Windows:** all Git operations require Git for Windows 2.56.1.windows.1 or newer,
  including when you select your own Git in Preferences
  ([security fixes](SECURITY.md#git-version-requirements)).
- **Hosting:** only GitHub's account sign-in has been checked against the real service.
  GitHub Enterprise Server, GitLab, Bitbucket, Azure DevOps, Gitea and Forgejo are tested against
  local fixtures. Inline capabilities and limits differ by host; see [Hosting](HOSTING.md).
- **Languages** cover Rocket's interface. Git and provider diagnostics,
  extension content and long-form guides can retain their original language.
- **Integration acceptance:** Jira is checked against its API documentation and mock
  services, without a live tenant. AI conflict proposals have also been checked with
  a real Astra response through localhost MCP using synthetic code; the separate
  Claude Code/Codex CLI provider paths still use stand-ins in acceptance tests.
- **Map and Insights:** Modules reads Rust, JavaScript and TypeScript, Python, Go, Java
  and Kotlin, C, C++, Objective-C, Objective-C++, C#, Lua, PowerShell and Bash as text.
  HTML and CSS links follow local assets in the selected commit. GitHub Actions links
  use literal paths in block-form workflows. Rust links direct `include_str!` and
  `include_bytes!` calls with literal paths. Macro expansion, `cfg`, C
  preprocessing, other build constraints and imports computed at runtime are outside
  the analysis. Insights counts a loaded sample of up to 500
  pull requests; time to first review is measured on GitHub, GitHub Enterprise Server,
  Gitea and Forgejo only, and missing data is named rather than estimated.
- **Partial actions** (single lines, hunks) cover specific text cases; other files need a
  whole-file action. The CLI and MCP service cover a subset of the desktop.

## Project structure

| Folder | What it holds |
| --- | --- |
| `crates/rocket-ui` | The desktop app (egui/eframe). |
| `crates/rocket-git` | Git execution, previews, write coordination and recovery. |
| `crates/rocket-integrations` | Extension packages and the Lua worker. |
| `crates/rocket-cli` | The command-line interface. |
| `crates/rocket-mcp`, `crates/rocket-mcp-control` | The localhost UI automation service. |
| `crates/rocket-terminal`, `crates/rocket-spell` | The terminal and commit-message spelling. |
| `runtime/` | Reviewed bundled runtimes and their provenance. |
| `tools/` | Build scripts and focused tests ([guide](tools/README.md)). |

## Documentation

- [Website](https://jasxtd.github.io/Rocket/): an overview with screenshots and a
  30-second video.
- [Wiki](docs/wiki/Home.md): first commit, everyday work, remotes and recovery.
- [User guide](crates/rocket-ui/src/guide.md): every desktop workflow in detail.
- [Agents](docs/Agents.md), [Repository map](docs/wiki/Repository-map.md) and
  [Insights](docs/Insights.md).
- [CLI](CLI.md), [Hosting](HOSTING.md), [Extensions](docs/wiki/Integrations.md) and the
  [extension API](INTEGRATIONS.md).
- [Privacy policy](PRIVACY.md), [Security](SECURITY.md), [Dependencies](DEPENDENCIES.md)
  and the [Changelog](CHANGELOG.md).

## Contributing

Bug reports, ideas and pull requests are welcome; see [Ask for a feature](#ask-for-a-feature).
Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and report security problems privately as
[SECURITY.md](SECURITY.md) describes.

## Development credits

Created and maintained by [JasXTD](https://github.com/JasXTD), with development
assistance from OpenAI Codex and Anthropic Claude Code.

## License

Licensed under either [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.
See [third-party notices](THIRD-PARTY-NOTICES.md) for bundled components.
