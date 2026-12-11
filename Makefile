.PHONY: help build build-release run-tcp run-grpc run-axum test test-axum test-grpc test-tcp coverage \
	db-up db-down db-wait migrate sqlx-prepare docker-up docker-down docker-build docker-logs clean fmt lint \
	gateway-build gateway-run gateway-fmt gateway-lint gateway-test gateway-mod-tidy

help:
	@echo "Available targets:"
	@echo "  build           - cargo build (debug)"
	@echo "  build-release   - cargo build --release"
	@echo "  run-tcp         - run TCP server (HOST=:: TCP_PORT=8080)"
	@echo "  run-grpc        - run gRPC server (HOST=:: GRPC_PORT=8081)"
	@echo "  run-axum        - run REST server (HOST=:: AXUM_PORT=8082)"
	@echo "  test            - run full test suite"
	@echo "  test-axum       - run tests/server_axum_test.rs only"
	@echo "  test-grpc       - run tests/server_grpc_test.rs only"
	@echo "  test-tcp        - run tests/server_tcp_test.rs only"
	@echo "  coverage        - generate HTML coverage report (docs/coverage)"
	@echo "  db-up           - start db container and wait until healthy"
	@echo "  db-down         - stop db container"
	@echo "  migrate         - run sqlx migrations"
	@echo "  sqlx-prepare    - regenerate .sqlx offline query cache"
	@echo "  docker-build    - build all docker compose images"
	@echo "  docker-up       - build and start the full docker compose stack"
	@echo "  docker-down     - stop the docker compose stack"
	@echo "  docker-logs     - tail logs of all docker compose services"
	@echo "  fmt             - cargo fmt"
	@echo "  lint            - cargo clippy"
	@echo "  clean           - cargo clean"
	@echo ""
	@echo "API Gateway (Go) targets:"
	@echo "  gateway-build   - build api-gateway binary (cd api-gateway && go build)"
	@echo "  gateway-run     - run api-gateway (cd api-gateway && go run .)"
	@echo "  gateway-test    - run api-gateway tests (cd api-gateway && go test ./...)"
	@echo "  gateway-fmt     - format api-gateway code (cd api-gateway && go fmt ./...)"
	@echo "  gateway-lint    - lint api-gateway code (cd api-gateway && golangci-lint run)"
	@echo "  gateway-mod-tidy - tidy api-gateway go.mod (cd api-gateway && go mod tidy)"

HOST ?= ::
TCP_PORT ?= 8080
GRPC_PORT ?= 8081
AXUM_PORT ?= 8082
COMPOSE = docker compose --env-file .env -f docker/docker-compose.yml

build:
	cargo build

build-release:
	cargo build --release

run-tcp: db-wait
	set -a; . ./.env; set +a; cargo run -- --tcp --host $(HOST) --port $(TCP_PORT)

run-grpc: db-wait
	set -a; . ./.env; set +a; cargo run -- --grpc --host $(HOST) --port $(GRPC_PORT)

run-axum: db-wait
	set -a; . ./.env; set +a; cargo run -- --axum --host $(HOST) --port $(AXUM_PORT)

test: db-wait
	set -a; . ./.env; set +a; cargo test

test-axum: db-wait
	set -a; . ./.env; set +a; cargo test --test server_axum_test

test-grpc: db-wait
	set -a; . ./.env; set +a; cargo test --test server_grpc_test

test-tcp: db-wait
	set -a; . ./.env; set +a; cargo test --test server_tcp_test

coverage: db-wait
	set -a; . ./.env; set +a; \
	cargo llvm-cov clean --workspace && \
	cargo llvm-cov --html --output-dir docs/coverage

db-up:
	$(COMPOSE) up -d --wait db

# waits for postgres to accept connections before running commands that need it
db-wait: db-up
	until docker exec filevault-db pg_isready -U filevault -d filevault >/dev/null 2>&1; do sleep 1; done

db-down:
	$(COMPOSE) stop db

migrate: db-wait
	set -a; . ./.env; set +a; sqlx migrate run

sqlx-prepare: db-wait
	set -a; . ./.env; set +a; cargo sqlx prepare -- --all-targets

docker-build:
	$(COMPOSE) build

docker-up:
	$(COMPOSE) up -d --build

docker-down:
	$(COMPOSE) down

docker-logs:
	$(COMPOSE) logs -f

fmt:
	cargo fmt

lint:
	cargo clippy --all-targets

clean:
	cargo clean

# API Gateway (Go) targets
gateway-build:
	cd api-gateway && go build -o ../bin/api-gateway

gateway-run:
	cd api-gateway && go run .

gateway-test:
	cd api-gateway && go test ./...

gateway-fmt:
	cd api-gateway && go fmt ./...

gateway-lint:
	cd api-gateway && golangci-lint run

gateway-mod-tidy:
	cd api-gateway && go mod tidy
