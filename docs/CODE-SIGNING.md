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

Nothing has been bought. The release workflow (`.github/workflows/release.yml`) can get a signing step once a
certificate or SignPath is set up.
