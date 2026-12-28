# Build packages for your own mirror

For a single host, [import an OCI image](../guides/images.md#import).
To supply packages to several hosts, build them on Linux and serve them from
your own mirror. Run the following commands from the repository root.

## Check the manifest

`packaging/m2images.json` defines the supported aliases, distribution versions,
revisions, builders, artifacts, boot arguments and mirror object keys.
The API uses the same manifest as the build scripts.
See `packaging/m2images.schema.json` for the file format.

```sh
python3 scripts/m2image-manifest.py validate
./scripts/build-m2images.sh --list
```

## Build

Run each command on a host of the matching architecture.

```sh
# On x86_64
./scripts/build-m2images.sh --arch x86_64

# On ARM64
./scripts/build-m2images.sh --arch aarch64
```

To build a single package, set `ALIAS` to a name from `--list` and run
`./scripts/build-m2images.sh --alias "$ALIAS"` on the target architecture.

The builders use `sudo` for mounts and ownership-preserving extraction.
They create ext4 files with `mkfs.ext4 -d`. Alpine and Ubuntu use their official
base archives. Rocky uses the Container-Base archive pinned by
`ROCKY_CONTAINER_BUILD` and runs `dnf` in a temporary chroot.

## Verify and serve the packages

Each build writes `<alias>.tar.zst` and `SHA256SUMS` under
`dist/m2images/<arch>/`. Verify the files on each build host.

```sh
cd "dist/m2images/$(uname -m)"
sha256sum -c SHA256SUMS
tar --list --zstd --file "$ALIAS.tar.zst"
```

Gather both architecture directories under the same `dist/m2images/` root.
The catalog needs every package for both architectures. From the repository
root, generate it after collecting the files.

```sh
python3 scripts/m2image-manifest.py catalog \
  --dist-dir dist/m2images --output dist/m2images/catalog.json
```

Serve each package at its `registryKey` from the manifest. Put `catalog.json`
at the mirror root once all packages are available. On each Firecrab host,
set `FIRECRAB_IMAGE_BASE_URL` to that root URL and restart the API.
Package installation requires `tar` and `zstd`.
The [kernel registry](../guides/kernels.md) has its own setting.
