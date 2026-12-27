# Signed builds

SprockyCAD's downloads are built unsigned, so macOS and Windows warn the
first time one is opened. Signing needs certificates that belong to a person
or company and cost money, so they cannot be part of the repository. This
page says what to get and where to put it. Once the secrets below exist, the
build signs by itself; nothing else changes.

## macOS

The build signs and notarizes the `.dmg` when these repository secrets are
set (Settings → Secrets and variables → Actions):

| Secret | What it is |
|---|---|
| `MACOS_CERT_P12` | A *Developer ID Application* certificate with its private key, exported from Keychain Access as a `.p12` file and base64 encoded (`base64 -i cert.p12 \| pbcopy`) |
| `MACOS_CERT_PASSWORD` | The password chosen when exporting the `.p12` |
| `APPLE_ID` | The Apple ID email of the developer account |
| `APPLE_TEAM_ID` | The ten-character team ID from the developer account's membership page |
| `APPLE_APP_PASSWORD` | An app-specific password for that Apple ID, made at account.apple.com |

The certificate comes from an Apple Developer Program membership (paid
yearly). With only the first two secrets the app is signed but not notarized,
and macOS still warns. With all five, it opens like any other downloaded app.

This path is written but has not been run: there has been no certificate to
try it with. The first build after the secrets are added is the test. The
installer step never fails the build, so a mistake here leaves the release
unsigned, not missing.

## Windows

Windows trusts an installer signed with a code-signing certificate from a
certificate authority. Since 2023 those keys must live on a hardware token or
in a cloud signing service, so a file in a secret is no longer enough. The
two practical routes are Azure Trusted Signing (a monthly subscription, signs
from a GitHub workflow) and a certificate authority's own cloud signing.
Neither is wired in yet: it depends on which one is chosen.

## Linux

AppImages are not signed and Linux does not warn about them.
