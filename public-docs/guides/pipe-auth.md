# Auth

Use `PUT /api/pipe/auth/{provider}` to connect an account. Firecrab verifies the
credentials before saving them. Each host keeps one connection per provider.
Supported Pipe services reuse that connection without asking for a second login.

Inspect connections with `GET /api/pipe/auth`.
Use the same PUT request to rotate credentials or `DELETE /api/pipe/auth/{provider}` to disconnect.
Send credentials in the request body over a trusted connection. Keep them out of command lines and logs.

| Provider | Credentials | Available Pipe service |
| --- | --- | --- |
| GitHub | Personal access token (classic) with `read:packages` | GHCR in Pipe Registry |
| AWS | Access key ID, secret access key, region, optional session token | The account's private Amazon ECR registry in Pipe Registry |
| Firecrab | Account integration token issued by [console.firecrab.dev](https://console.firecrab.dev/#account) | Firecrab account identity |

For Firecrab, open **Account integration** in the console and issue a token.
Send the one-time `fca_` token to `PUT /api/pipe/auth/firecrab`.
Firecrab verifies it at `https://console.firecrab.dev/api/account` and displays
the verified account ID, email, and token expiry. The token has only
`account:read` permission. It does not create a console browser session.

Account integration tokens expire after 90 days by default. Choose 1–365 days
when issuing one. A console token rotation or revocation invalidates the old
token immediately. Replace it with the same PUT request.
Disconnecting removes the saved credential from this host.
Revoke the token in the console to disable it.

Existing prototype shared Tunnel credentials are removed when the host starts;
reconnect with an account integration token. Other providers are preserved.
Firecrab account credentials are never used for image registries.

GitHub authentication checks the token owner's identity and package scope. If an
organization requires SSO, authorize the token for that organization. GitHub
Packages requires a classic token; see [GitHub registry authentication](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry#authenticating-to-the-container-registry).

AWS authentication calls `ecr:GetAuthorizationToken` in the selected region.
The IAM principal also needs `ecr:DescribeRepositories` and permission to pull
the requested repositories.
Firecrab signs requests with AWS Signature Version 4 and supplies the session
token when present. It requests an ECR login token for each registry operation,
so you do not have to refresh the ECR password manually.
Temporary AWS access keys still expire and must be replaced in Auth.
See [ECR authorization tokens](https://docs.aws.amazon.com/AmazonECR/latest/APIReference/API_GetAuthorizationToken.html).

Pipe Registry discovers these registries automatically. A failed replacement
keeps the previous connection. Disconnect removes only that provider's shared
authentication. Independently saved registry logins and pulled images remain.
Existing Docker Hub, Harbor, GHCR and ECR direct logins remain supported.
AWS signing keys can also be referenced by [PipeStorage](pipe-storage.md).
Each S3 connection verifies its own bucket/prefix permissions. AWS disconnect is
blocked while a storage connection references it. Credential replacement rechecks
those connections; restart/redeploy bound services to deliver new keys to guests.
AWS Auth enables paginated ECR repository discovery. Direct ECR password
logins cannot list repositories. Public ECR still uses direct authentication.

Credentials stay in the existing owner-only SQLite database. They are not
application-encrypted. GET, PUT and DELETE responses never return credential values. Browser storage does not keep the entered credentials. These API routes
use the same request size, origin and concurrency protections as other Pipe
routes:

- `GET /api/pipe/auth`: list connected providers and available services.
- `PUT /api/pipe/auth/github`: verify and save `{ "provider": "github", "token": "…" }`.
- `PUT /api/pipe/auth/aws`: verify and save `{ "provider": "aws", "accessKeyId": "…", "secretAccessKey": "…", "region": "ap-northeast-2", "sessionToken": "…" }`.
- `PUT /api/pipe/auth/firecrab`: verify and save `{ "provider": "firecrab", "token": "…" }`.
- `DELETE /api/pipe/auth/{provider}`: disconnect a provider.

Firecrab metadata returns the verified email as `account`, the stable UUID as
`accountId`, the token's Unix-millisecond expiry as `expiresAt`, `registry: null`,
and `services: []`. Account connection responses contain no token.
