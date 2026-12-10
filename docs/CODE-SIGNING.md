# Code signing (why Windows warns about the installer)

Windows SmartScreen shows **"Windows protected your PC"** for installers that are not signed with a
code-signing certificate, or that are new and not downloaded by many people yet. Kickgate's installer is
not signed yet. Users can click **More info → Run anyway**.

## Options (checked November 2026, prices change)

| Option | Cost | Notes |
|---|---|---|
| **SignPath Foundation** (signpath.org) | Free for open-source projects | Apply with the GitHub repo. Signing runs in GitHub Actions; the certificate is issued to SignPath Foundation for the project. Needs an OSI license (GPL-3.0 is fine), a public build, and some project activity. **Recommended first step.** |
| **Certum Open Source Code Signing** | Roughly €30–70 per year, plus a card reader/token the first time | For individual open-source developers; identity check with ID card. Key lives on a smart card or in Certum's cloud (SimplySign), so signing in GitHub Actions is harder. |
| **Microsoft Artifact Signing** (formerly Trusted Signing) | About $10 per month | Cheapest commercial option and works well with GitHub Actions, but identity validation for individuals has been limited to some countries; check if Bulgaria is supported before paying. |
| **Classic OV certificate** (Sectigo, DigiCert, SSL.com...) | Roughly $200–500 per year | Since 2023 the key must be on a hardware token or cloud HSM. |
| **EV certificate** | Roughly $300–700 per year | No longer skips SmartScreen instantly (Microsoft changed this in 2024), so not worth the extra cost. |

Even with a certificate, SmartScreen may still warn for the first downloads until the file builds reputation.

Nothing has been bought.

## Turning on SignPath (the release workflow is ready)

`.github/workflows/release.yml` already has the signing steps. They stay off until these are set, so
releases keep working unsigned in the meantime:

1. Apply at [signpath.org](https://signpath.org) for the free open-source plan with the repository
   `F1Grass/Kickgate` (license GPL-3.0). They review the project; this can take a while.
2. When accepted, in SignPath: add the predefined **GitHub.com** trusted build system to the organization,
   link it to the Kickgate project, and install the SignPath GitHub App on the repository.
3. In SignPath, make an artifact configuration whose root is a `<zip-file>` holding the `.exe` (GitHub
   uploads artifacts as a zip), and note the project slug and signing policy slug (for example
   `release-signing`).
4. In GitHub → repository Settings → Secrets and variables → Actions:
   - secret `SIGNPATH_API_TOKEN` (a CI user's API token from SignPath)
   - variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_POLICY_SLUG`
5. Run the Release workflow as usual. The installer is uploaded, signed by SignPath and then attached to
   the draft release.
