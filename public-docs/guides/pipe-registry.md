# Pipe Registry

Pipe Registry connects to Docker Hub, GitHub Container Registry (GHCR), Amazon
ECR, and Harbor. It pulls OCI container images to the API host without a Docker
daemon. Image uploads are managed by the source registry.

Connect AWS or GitHub in [Auth](pipe-auth.md) to share provider credentials.
Use `PUT /api/pipe/registries/{registry}` for a direct login. Supply the exact registry host and port.
Use a provider token with pull access. For private ECR the username is `AWS` and a direct password expires after 12 hours.
Replace a login with the same PUT request or delete it with `DELETE /api/pipe/registries/{registry}`.

1. List repositories and tags with the [API](#api). Follow the returned page or tag cursor.
2. Start `POST /api/pipe/registry-transfers` with `{"action":"pull","reference":"registry.example.org/team/app:latest"}`.
3. Keep the returned alias and poll `GET /api/pipe/registry-transfers/{id}`.
4. Inspect `GET /api/pipe/registry-images` for the pinned source. To create a bootable image, follow [OCI import](oci.md).

ECR login passwords cannot call the signed AWS `DescribeRepositories` API.
Connect AWS in [Auth](pipe-auth.md) with `ecr:DescribeRepositories` access
to browse private ECR repositories. Shared AWS authentication issues registry
passwords on demand and supports repository pagination.

A direct ECR password only gives access to previously pulled repository names.
An empty local list says nothing about the remote inventory.

Pulls run in the background. Keep the transfer ID for status checks.
Stopping the API stops active jobs. Downloaded images stay on disk.
Two pulls can run at once. A retry reuses verified local blobs.
A pull retains the selected platform's config and compressed layers. It does not
retain other platforms, signatures, or attestations. These retained images are
separate from M2Image packages and the MicroRegistry catalog.

Credentials are write-only in API responses. They are stored in the owner-only
SQLite database. Removing a login retains downloaded images. Credentials are
scoped to their exact registry, including its port. A custom Harbor hostname must
be registered before Pipe accepts its tag queries or pull requests. Pulls verify
SHA-256 content digests.

## API

| Endpoint | Action |
| --- | --- |
| `GET /api/pipe/registries` | Saved registry hosts, providers, usernames, and optional ECR `accountName`; no secrets |
| `PUT /api/pipe/registries/{registry}` | Save `{username, secret}`; optional ECR `accountName` or `provider: "harbor"` for a custom Harbor host |
| `DELETE /api/pipe/registries/{registry}` | Remove one saved login |
| `GET /api/pipe/registries/{registry}/repositories?page=…` | Repository names, `nextPage`, and `listingSupported`; AWS Auth also returns `nextCursor`, passed as `cursor` on the next request |
| `GET /api/pipe/registry-tags?reference=…&last=…` | One tag page and optional `nextLast` cursor |
| `POST /api/pipe/registry-transfers` | Start `{action: "pull", reference}`; returns 202 |
| `GET /api/pipe/registry-transfers/{id}` | Transfer status; ID is the POST response's `alias` |
| `GET /api/pipe/registry-images` | Retained OCI metadata and digest-pinned `templateAlias` for M2Image builds |

Harbor discovery uses its `/api/v2.0/repositories` API. Tag lookups and pulls use
its OCI Distribution API and registry token service. Catalog pagination does not
follow provider-supplied URLs with saved credentials.

Backend tests use loopback registries and catalog services. Live checks require a registry and credentials.
