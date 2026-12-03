# Laravel DataTables for Rust

Serve server-side DataTables responses from Laravel Rust model queries. This repository contains the Rust crate and a runnable SQLite example.

```rust
use laravel::axum::Json;
use laravel_datatables_rust::{DataTables, Page};

async fn users(datatables: DataTables) -> laravel::Result<Json<Page>> {
    datatables.query(User::query()).json().await
}
```

`DataTables` extracts the request parameters. The model implements `Into<UserRow>` to supply the integer ID and display name. The adapter loads the query results and applies global search, ID ordering, and pagination in memory.

## Run the SQLite demo

From the repository root:

```sh
cd examples/sqlite
sqlite3 -bail database/users.sqlite < database/demo.sql
DB_CONNECTION=sqlite DATABASE_URL=sqlite://database/users.sqlite \
  APP_URL=http://127.0.0.1:18348 SESSION_DRIVER=memory \
  cargo run --locked -- serve --host=127.0.0.1 --port=18348
```

Open <http://127.0.0.1:18348/> to review the table. The page loads the DataTables JavaScript and CSS from the official CDN.

## Checks

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```
