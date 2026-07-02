default:
    @just --list

# Run pre-commit hooks on all files, including autoformatting
pre-commit-all:
    pre-commit run --all-files

# Run 'cargo run' on the project
run *ARGS:
    cargo run {{ARGS}}

# Run 'bacon' to run the project (auto-recompiles)
watch *ARGS:
	bacon --job run -- -- {{ ARGS }}

# Run the Vite dev server (proxies API calls to the Rust dashboard on :8080)
frontend-dev:
    cd frontend && npm run dev

# Frontend type checks + unit tests + build smoke test
frontend-check:
    cd frontend && npm run check && npm run test:unit && npm run build

# Frontend Playwright e2e tests (mocked API)
frontend-e2e:
    cd frontend && npm run test:e2e

# Build the frontend into frontend/dist
frontend-build:
    cd frontend && npm run build
