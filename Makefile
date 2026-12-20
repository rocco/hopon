.PHONY: check build browser dev-api dev-widget

check:
	cargo fmt --all --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked
	python3 -m unittest discover -s tests/operations
	npm --prefix widget run typecheck
	npm --prefix widget test

build:
	docker build -t hopon:local .
	npm --prefix widget run build

browser:
	docker build -t hopon:test .
	npm --prefix widget run build
	HOPON_TEST_IMAGE=hopon:test npm --prefix widget run test:browser

dev-api:
	docker compose up --build api

dev-widget:
	npm --prefix widget run dev
