# GitRocket Microsoft Store submission

These notes record the Windows MSIX packaging checks and Partner Center guidance.
The publisher reports that Microsoft accepted
[GitRocket](https://apps.microsoft.com/store/detail/9N8DMN87HF0S?cid=DevShareMCLPCS).
The local test results below are separate from Microsoft's certification decision.
The Inno Setup installer and portable ZIP remain supported separately.

The replacement Windows Store candidate is Rocket **0.92.9**, MSIX **1.92.9.0**
for x64. The package is built and audited; WACK passed all 13 required checks
and nine of 11 optional checks. All ten installed lifecycle cases passed,
including upgrade to the final payload and uninstall. Microsoft rejected
the 1.92.8.0 submission's `unvirtualizedResources` capability on 7 December 2026.
The replacement uses a separate Windows-managed profile and normal write
redirection. The candidate SHA-256 is
`bc1be7844536a111f9f230513902c152187fe090f98d6b4e48c10708783bd05d`.
The validation record is in
`tools/maintenance/store-virtualization-20261207/VALIDATION.md`.
The local package checks are complete. Keep the
[public privacy page](https://jasxtd.github.io/Rocket/privacy.html) in sync with
the Store profile's removal at uninstall, and verify that URL after deployment.
Partner Center uploads and submissions are performed by the publisher.

The two optional WACK findings are debug metadata in the bundled
`Microsoft.Identity.Client.NativeInterop.dll` and process-launch API references
in Git and Rocket executables. They remain recorded in the report; vendor
binaries were not modified to suppress the findings. Local WACK success is not
Microsoft Store approval of the package or its `runFullTrust` request.

## Product identity

| Partner Center field | Value |
| --- | --- |
| Display name | GitRocket |
| Package/Identity/Name | `TwinCatz.GitRocket` |
| Package/Identity/Publisher | `CN=3C1B7D92-578D-491F-BAF8-AED91B184402` |
| Package/Properties/PublisherDisplayName | `TwinCatz` |

Use the exact assigned identity. The Store signs MSIX packages during publishing;
the local candidate does not include a private signing key. Installation outside
the Store requires a separately trusted signature. See Microsoft's
[package requirements](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements).

## Privacy policy

The policy source is [PRIVACY.md](../PRIVACY.md); its website page is
[privacy.html](privacy.html). The intended Partner Center URL is
`https://jasxtd.github.io/Rocket/privacy.html`. Confirm that the page is deployed
and publicly accessible before using that URL in a submission; local preparation
does not publish it.

Declare that GitRocket accesses personal information: Git author/committer
identities, connected account information and user-provided content can contain
personal data. Local processing does not mean the app never accesses such data.
The policy distinguishes local storage, remote Git/hosting operations, optional
AI/extensions/MCP, update services, diagnostics and retained data after uninstall.
General privacy questions use GitHub Issues without publishing private details;
the policy contains no personal email address.

## Generative AI declaration

In **Properties → Product declarations**, select **This product incorporates
generative AI features**. This applies when a user chooses a third-party tool to
generate content. [Microsoft’s MSIX product declarations](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/product-declarations#this-product-incorporates-generative-ai-features)

In each submitted Store description, identify the optional AI commit drafts,
branch reviews, conflict suggestions and code generation in Agents. Explain
that the chosen provider may receive prompts and repository content. Set the
listing’s Support URL to [GitRocket Issues](https://github.com/JasXTD/Rocket/issues)
and direct users there to report inappropriate AI output without posting private
code or credentials. Maintainers must review reports and act on them. Microsoft
also requires the generated content to comply with applicable Store policies.
[Microsoft Store policy 11.16](https://learn.microsoft.com/en-us/windows/apps/publish/store-policies#1116-live-generative-ai-content)

## runFullTrust explanation

Paste into the corresponding restricted-capability field:

> GitRocket is a native Windows desktop Git client. It needs standard-user desktop
> access to read and modify repositories the user selects, run its bundled Git and
> SSH helpers, and support user-initiated terminal and external editor/diff/merge
> workflows. These operations use Win32 processes and files outside an
> AppContainer's private storage. The application runs without administrator
> privileges and refuses elevated startup. Its embedded Lua extensions use a
> separate restricted worker; this capability does not remove that worker's
> isolation. MSIX installations use Windows-managed application updates.

`runFullTrust` is the declaration for a desktop process running at normal user
integrity; it is not an elevation request. GitRocket does not declare
`allowElevation`. Microsoft's
[capability documentation](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/app-capability-declarations)
describes this distinction.

## Standard Store storage

Version 1.92.9.0 removes `unvirtualizedResources` and both declarations that
disabled Windows write redirection. The only requested restricted capability is
`runFullTrust`. Store settings and drafts use the package's own profile and
survive updates. Windows removes that profile at uninstall. External repositories
and existing SSH keys retain their user locations.

The [virtualization documentation](https://learn.microsoft.com/en-us/windows/msix/desktop/flexible-virtualization)
describes this storage and uninstall behavior.

## Notes for certification

Suggested reviewer notes:

> This submission updates GitRocket to 0.92.9 (MSIX 1.92.9.0) and removes the
> denied unvirtualizedResources capability. The package uses standard Windows
> file and registry write redirection and requests only runFullTrust.
> GitRocket is a desktop Git client. Local repository browsing, history and change
> inspection can be tested without a hosting account. Use a disposable local Git
> repository for tests that change files or history. Remote hosting and agent
> integrations are optional and use accounts/tools supplied by the user. No
> developer credentials or SSH keys are included in the package.
>
> Open a local repository and select Agents → New session to see Claude Code,
> Codex and GitHub Copilot CLI. Generating text or code requires a configured
> tool. The Store description identifies these optional generative AI features
> and directs users to the Support link to report inappropriate output.
>
> Git is bundled for offline local repository operations. The Store build's Help
> update command opens Windows-managed update guidance; it does not replace its
> own package using GitHub downloads. Store settings, drafts and recovery data
> use a separate profile, preserved during updates and removed at uninstall.
> External repositories and existing SSH keys retain their user locations.

## Validation and submission boundary

- Check the package's SHA-256 against its verification record before upload.
- Run the installed Windows App Certification Kit against that exact package,
  inspect its report and address required failures. Processing an individual
  task successfully or returning exit code zero is not the same as passing its
  tests. Record optional warnings separately rather than hiding them.
- Review bundled dependency security updates separately: WACK does not establish
  that vendor components are free of known vulnerabilities. A changed runtime or
  rebuilt payload needs a new package verification and certification run.
- Before resubmitting, save the generative AI declaration and the updated Store
  description. Check the Support URL, privacy information and runFullTrust
  explanation. Replace the package that requested unvirtualizedResources.
- For the 0.92.9 resubmission, upload `Rocket-0.92.9-windows-x64-1.92.9.0.msix`
  under **Packages**. Wait for the upload to finish processing and check that
  Partner Center lists `TwinCatz.GitRocket` version `1.92.9.0` for x64. Save
  the new package, the AI declaration and the listing before submitting to the
  Store. [Microsoft’s certification process](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-certification-process)
- Local tests do not grant Store certification or restricted-capability approval.
  Upload and publication remain separate user actions.

The package verification and local certification report are saved under
`tools/maintenance/store-virtualization-20261207`. Never upload private profiles, raw user-state
inventories, test keys or local diagnostic logs as listing assets.
