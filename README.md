# Laravel DataTables for Rust

Serve server-side DataTables responses from Laravel Rust models, SQL query builders, and in-memory collections. This repository contains the Rust crate and a runnable SQLite example.

```rust
// Typed model builder. User implements Into<UserRow>.
datatables.eloquent(User::query()).json().await

// SQL builder. The query must select an integer id and a text name.
datatables.query(db::table("users")).json().await

// Rows already available in memory.
datatables.collection(rows).json()
```

In each example, `datatables: DataTables` is a handler parameter extracted from the HTTP request. The example targets an `id` and `name` table. Pass database builders before adding pagination. Existing query constraints are retained, and a requested sort replaces existing ordering. `query(User::query())` also works when you want display rows directly.

`eloquent` and `query` run counts, global search, ID ordering, and pagination in SQL. `eloquent` hydrates models for the requested page and honors eager loading on the supplied builder. SQLite SQL search follows SQLite's case matching rules. `collection` filters, sorts, and paginates the supplied rows in memory.

## Run the SQLite demo

From the repository root:

```sh
cd examples/sqlite
sqlite3 -bail database/users.sqlite < database/demo.sql
DB_CONNECTION=sqlite DATABASE_URL=sqlite://database/users.sqlite \
  APP_URL=http://127.0.0.1:18348 SESSION_DRIVER=memory \
  cargo run --locked -- serve --host=127.0.0.1 --port=18348
```

Open the demo and switch data sources using the links above the table:

- [Eloquent](http://127.0.0.1:18348/?source=eloquent) uses `/users/data`
- [Query Builder](http://127.0.0.1:18348/?source=query) uses `/users/query`
- [Collection](http://127.0.0.1:18348/?source=collection) uses `/users/collection`

The page loads DataTables JavaScript and CSS from the official CDN.

## Checks

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```
