# FileVault

<p>
  <img src="https://img.shields.io/badge/Rust-1.89%2B-orange?logo=rust" alt="Rust 1.89+" />
  <img src="https://img.shields.io/badge/Go-1.27.4-00ADD8?logo=go" alt="Go 1.27.4" />
  <img src="https://img.shields.io/badge/PostgreSQL-16-4169E1?logo=postgresql" alt="PostgreSQL 16" />
  <img src="https://img.shields.io/badge/API-Axum%20%2B%20Tonic-8b5cf6" alt="Axum and Tonic APIs" />
  <img src="https://img.shields.io/badge/Transports-HTTPS%20%2B%20gRPC%20%2B%20TCP-244c5a" alt="HTTPS, gRPC, and TCP" />
  <img src="https://img.shields.io/badge/Kafka-events-231F20?logo=apachekafka" alt="Kafka event delivery" />
  <img src="https://img.shields.io/badge/Redis-cache-DC382D?logo=redis" alt="Redis cache" />
  <img src="https://img.shields.io/badge/SHA--256-integrity-brightgreen" alt="SHA-256 integrity" />
</p>

FileVault is a Rust file-storage service with three interchangeable network
interfaces: an HTTPS API (Axum), a gRPC service, and a TLS-protected TCP
protocol. All three share the same PostgreSQL data layer and file-storage
service. Uploaded files are isolated by user, streamed to disk, and checked
with SHA-256.

The repository also includes a Docker Compose development stack, a Helm chart
for Kubernetes, and Go client/protobuf packages under `api-gateway/`.

## What it provides

- Registration and login, with 24-hour JWTs for authenticated requests.
- Per-user file upload, listing, download, and deletion.
- SHA-256 calculation and verification; uploads are limited to 100 MiB.
- Mutual TLS (mTLS) on the TCP, gRPC, and HTTPS listeners.
- PostgreSQL metadata and a transactional outbox relayed to Kafka.
- Redis-backed file metadata caching (one-hour TTL); the service can start
  without Redis, but caching is then disabled.
- Per-client-IP rate limiting: 100 requests per rolling 60-second window on
  each server instance.

## Architecture

| Component | Purpose | Compose port |
| --- | --- | ---: |
| `--tcp` | FileVault's TLS-protected TCP protocol | 8080 |
| `--grpc` | gRPC API defined in [`proto/filevault.proto`](proto/filevault.proto) | 8081 |
| `--axum` | HTTPS API, including `/health` | 8082 |
| PostgreSQL | Users, file metadata, migrations, and the event outbox | 5433 (host) |
| Kafka | File and account event delivery | 9094 (host) |
| Redis | Optional file metadata cache | 6379 |

The Rust binary is the server for all three transports; choose one mode per
process. The Go module contains generated protobuf code and client/transport
helpers, not a separately deployed gateway server.

## Go client packages

The Go module in [`api-gateway/`](api-gateway/) provides generated protobuf
types and a client facade for the `grpc`, `tcp`, and `axum` transports. It is
library code rather than a standalone CLI or gateway executable. The client
packages live under Go's `internal/` directory, so they are intended for use by
code within this module, not imported by unrelated Go modules.

Each client connection uses mTLS. Pass the CA, client certificate, client key,
and server name through `tlsconf.Options`. For example, from a Go source file
inside the `api-gateway/` module:

```go
func example() error {
    ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
    defer cancel()

    client, err := handlers.CreateClient(ctx, "grpc", "localhost:8081", tlsconf.Options{
        CAFile:     "../pki/ca/ca.crt",
        CertFile:   "../pki/client/client.crt",
        KeyFile:    "../pki/client/client.key",
        ServerName: "localhost",
    })
    if err != nil {
        return err
    }
    defer client.Close()

    if _, err := client.Login(ctx, "user@example.com", "password"); err != nil {
        return err
    }
    files, err := client.List(ctx, 1, 20)
    if err != nil {
        return err
    }
    fmt.Printf("Found %d files\n", len(files.Files))
    return nil
}
```

The example assumes the imports for `context`, `fmt`, and `time`, plus
`github.com/SIMIIIII/api-gateway/internal/handlers` and
`github.com/SIMIIIII/api-gateway/internal/tlsconf`. Use `"tcp"` with
`localhost:8080` or `"axum"` with `localhost:8082` to select another transport.
The client also exposes registration, upload, download, delete, and health
operations. Download writes to an `io.Writer`; discard partial output if it
returns an error.

Run the Go package tests from the module directory:

```bash
cd api-gateway
go test ./...
```

## Requirements

- Rust stable and Cargo. The Docker build currently uses Rust 1.89.
- `protoc` (`protobuf-compiler`) for generating gRPC code at build time.
- Native build tools for dependencies: CMake, a C/C++ toolchain, `pkg-config`,
  `libcurl` development files, and `libsasl2` development files.
- Docker with the Compose plugin for the local PostgreSQL, Kafka, and Redis
  services.
- `sqlx-cli` to run migrations from the host:

```bash
cargo install sqlx-cli --no-default-features --features postgres
```

## Quick start with Docker Compose

1. Create a local environment file and replace the example values:

   ```bash
   cp .env.example .env
   ```

   Set a strong `DB_PASSWORD` and `JWT_SECRET`. Keep `DATABASE_URL`'s password
   in sync with `DB_PASSWORD`; the example uses the Compose PostgreSQL host port
   `5433`.

2. Ensure the mTLS files exist at `pki/ca/ca.crt`,
   `pki/server/server.crt`, and `pki/server/server.key`. If you need to create
   local development certificates, run:

   ```bash
   bash ./generate_pki.sh
   ```

   **This script deletes and replaces existing files under `pki/`. Do not run
   it if you need to preserve the current certificates or keys.**

3. Start the database and supporting services, then apply migrations:

   ```bash
   docker compose --env-file .env -f docker/docker-compose.yml up -d db kafka redis
   make migrate
   ```

4. Build and start all three FileVault listeners:

   ```bash
   make docker-up
   ```

   The listeners are available on ports 8080 (TCP), 8081 (gRPC), and 8082
   (HTTPS). Check the HTTPS health endpoint using the development client
   certificate:

   ```bash
   curl --cacert pki/ca/ca.crt \
     --cert pki/client/client.crt --key pki/client/client.key \
     https://localhost:8082/health
   ```

   Stop the stack with `make docker-down`.

## Local Rust development

Copy and edit `.env` as above, make sure the required mTLS files exist, then
start PostgreSQL, Kafka, and (optionally) Redis:

```bash
docker compose --env-file .env -f docker/docker-compose.yml up -d db kafka redis
make migrate
```

Run one transport at a time:

```bash
make run-axum HOST=127.0.0.1
make run-grpc HOST=127.0.0.1
make run-tcp HOST=127.0.0.1
```

The Make targets load `.env`; the defaults are `HOST=::`, `AXUM_PORT=8082`,
`GRPC_PORT=8081`, and `TCP_PORT=8080`. To run the binary directly, provide the
mode, host, and port explicitly:

```bash
cargo run -- --axum --host 127.0.0.1 --port 8082
cargo run -- --grpc --host 127.0.0.1 --port 8081
cargo run -- --tcp --host 127.0.0.1 --port 8080
```

Use `--test` to select `DATABASE_URL_TEST` and the `tests/` runtime directories.
The normal runtime writes uploaded data below `server_files/<user-id>/` and
transfer history below `log_files/`.

## Configuration

| Variable | Required | Default / purpose |
| --- | --- | --- |
| `DATABASE_URL` | Yes | PostgreSQL connection string for normal runtime |
| `DATABASE_URL_TEST` | For `--test` | PostgreSQL connection string for test runtime |
| `JWT_SECRET` | Yes | Secret used to sign JWTs |
| `BCRYPT_COST` | No | Password-hashing cost; defaults to `12`, valid range `4`–`31` |
| `KAFKA_BROKERS` | No | Kafka brokers; defaults to `localhost:9094` |
| `REDIS_URL` | No | Redis URL; defaults to `redis://127.0.0.1:6379/` |
| `KAFKA_PARTITIONS` | No | Topic partition count; defaults to `3` |
| `KAFKA_REPLICATION` | No | Topic replication factor; defaults to `1` |

Compose sets container-to-container addresses for Kafka and Redis. The service
creates the `file-events` and `file-events-dlq` topics when possible. PostgreSQL
stores outgoing events transactionally before the Kafka relay publishes them.

## HTTPS API

Every HTTPS request, including `/health`, must present a client certificate
signed by the configured CA. Authenticated file routes also require a bearer
token. Registration and login return a JWT.

| Method | Path | Purpose | Authentication |
| --- | --- | --- | --- |
| `GET` | `/health` | Health check | mTLS |
| `POST` | `/auth/register` | Register (`fullname`, `username`, `email`, `password`) | mTLS |
| `POST` | `/auth/login` | Login (`email`, `password`) | mTLS |
| `POST` | `/auth/log_with_token` | Validate a token and record login | mTLS |
| `GET` | `/list` | List files (`page`, `limit`) | mTLS + JWT |
| `POST` | `/` | Upload a multipart file | mTLS + JWT |
| `GET` | `/files/{id}` | Download a file; supports byte ranges | mTLS + JWT |
| `DELETE` | `/files/{id}` | Delete a file | mTLS + JWT |

Example requests (requires `curl` and `jq`):

```bash
TLS=(--cacert pki/ca/ca.crt --cert pki/client/client.crt --key pki/client/client.key)

TOKEN=$(curl "${TLS[@]}" -sS https://localhost:8082/auth/register \
  -H 'Content-Type: application/json' \
  -d '{"fullname":"Example User","username":"example","email":"user@example.com","password":"change-me"}' \
  | jq -r .token)

curl "${TLS[@]}" -sS -X GET https://localhost:8082/list \
  -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"page":1,"limit":20}'

curl "${TLS[@]}" -sS https://localhost:8082/ \
  -H "Authorization: Bearer $TOKEN" \
  -F 'file=@README.md'

curl "${TLS[@]}" -sS https://localhost:8082/files/1 \
  -H "Authorization: Bearer $TOKEN" \
  -o downloaded-file
```

The token expires after 24 hours. Do not use the example password or local
development certificates in a production environment.

## Database migrations and SQLx

With `.env` populated and PostgreSQL running:

```bash
make migrate
make sqlx-prepare
```

`make sqlx-prepare` refreshes the checked-in `.sqlx` query metadata. Run it
after changing SQL queries so offline builds remain up to date.

## Tests and development commands

The Rust integration tests need a migrated database configured through
`DATABASE_URL_TEST` and a `JWT_SECRET`. The Make test targets start the Compose
database, but do not create or migrate a separate test database for you.

```bash
cargo test
make test-axum
make test-grpc
make test-tcp
make fmt
make lint
```

Useful targets include `make build`, `make build-release`, `make docker-build`,
`make docker-logs`, `make coverage`, and `make help`. The Go client packages
can be tested separately with:

```bash
cd api-gateway
go test ./...
```

## Kubernetes

The Helm chart is in [`charts/filevault/`](charts/filevault/). It can run the
same image in `tcp`, `grpc`, or `axum` mode. Before installing, provide:

- A Secret named by `secrets.database` with a `DATABASE_URL` key.
- A Secret named by `secrets.jwt` with a `JWT_SECRET` key.
- A Secret named by `secrets.pki` containing `ca.crt`, `server.crt`, and
  `server.key`.
- An existing file-storage PVC, configured as `persistence.existingClaim`.
- A reachable PostgreSQL database with the migrations applied.

Kafka and Redis addresses can be set with `config.kafkaBrokers` and
`config.redisUrl`. The chart does not provision PostgreSQL, create the
storage PVC, or configure an ingress. See the [CI workflow](.github/workflows/ci.yml)
and [`tests/integration/kubernetes.sh`](tests/integration/kubernetes.sh) for an
example Helm deployment and end-to-end test.

## Repository layout

```text
src/
  axum/       HTTPS routes and handlers
  grpc/       gRPC service
  tcp/        TCP server and client-session handling
  kafka/      Event producer, outbox relay, consumer, and DLQ
  redis/      Optional metadata cache
  service.rs  Shared authentication and file operations
proto/        Shared protobuf contract
migrations/   PostgreSQL migrations
docker/       Compose files and the server image definition
charts/       Kubernetes Helm chart
api-gateway/  Go protobuf and client/transport packages
tests/        Rust and integration tests
```
