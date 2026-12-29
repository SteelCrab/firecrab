# PIPE database E2E and QA

Use disposable loopback databases. The QA runner starts its own API with a fresh
SQLite file and an absent helper socket. It does not contact the installed API,
change systemd units, or use existing VM state. Fixture tables have random
`qa_pipe_` names and are removed after success or failure.

## Real API, databases and TLS

On Linux with Docker, OpenSSL, Python 3, `psql`, and `mysql`:

```sh
cargo build -p firecrab-api --locked
bash scripts/ci-qa-pipe-databases.sh
```

This starts PostgreSQL 17 and MySQL 8.4 containers with randomly assigned
loopback ports and temporary data files. It generates a temporary CA and server
certificates with localhost/IP subject names. It verifies trusted certificates
and rejection without the CA. It runs the HTTP checks against both engines.
Container cleanup runs on success, failure, and interrupt. It removes only the
containers created by this run. Docker image layers may remain cached.

GitHub CI does not run these cases.

## Existing disposable fixtures

The Python runner can also use separately prepared test DBs. Supply password
authentication and fixture accounts that can create, read and drop tables in the
selected database. PostgreSQL uses the `public` schema. The URIs must use
`localhost`, `127.0.0.1`, or `::1`. Remote database hosts are rejected before SQL.

Set `FIRECRAB_TEST_POSTGRES_URI` and `FIRECRAB_TEST_MYSQL_URI` in the environment.
Use long, unique test passwords. Do not put URIs in shell history or command-line
arguments. For TLS checks, also set `FIRECRAB_TEST_POSTGRES_CA` and
`FIRECRAB_TEST_MYSQL_CA` to PEM CA files. Then run:

```sh
python3 scripts/test-pipe-databases.py --api target/debug/firecrab-api \
  --require-tls --output target/qa/pipe-databases.json
```

Without CA files, omit `--require-tls`. Certificate checks are then reported
as `WARNING`. Missing databases or clients fail the run. No successful check is
reported for missing prerequisites.

## Coverage

Verify login with both engines, TLS trust and rejection, quoted identifiers, pagination and bounded previews.
Check that connection metadata omits passwords and certificates. Inspect cleanup after a failure.
## Manual cloud acceptance

The local TLS fixtures test the provider connection path. They do not establish
access to an actual Supabase project or Amazon RDS instance. Record these checks
as `WARNING` until they are completed with a dedicated cloud test database:

1. Connect a Supabase direct URI and session-pooler URI on the available IP network.
2. Connect RDS PostgreSQL and RDS MySQL with the matching RDS CA bundle.
3. Reject an incorrect password, CA and inaccessible security-group configuration.
4. Read a table, restart the API, read it again, and remove the connection.
5. Confirm that source records remain unchanged and credentials are absent from responses/logs.

Retain source revision, dirty state, platform, command, exit code and artifact
paths. The JSON report contains these fields. An exported source tree can supply
`FIRECRAB_QA_SOURCE_REVISION` and `FIRECRAB_QA_SOURCE_DIRTY` (`0` or `1`).

## Runner cleanup contracts

```sh
python3 scripts/test-pipe-databases-qa.py
```

These tests use fake Docker commands to check remote-host refusal, cleanup after
container/TLS failures and propagation of QA failures. They do not prove
that Docker images boot; a run with real containers supplies that evidence.
