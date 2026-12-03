# Laravel DataTables for Rust

Serve server-side DataTables responses from Laravel Rust models, SQL query builders, and in-memory collections. This repository contains the Rust crate and a runnable SQLite example.

```rust
use laravel_datatables::{CollectionColumn, Column, DataTables};

// Return the models selected by the SQL query.
datatables
    .eloquent(Product::query())
    .columns([Column::new("sku"), Column::new("stock")])
    .json()
    .await

// Decode SQL results into an application struct implementing FromRow and Serialize.
datatables
    .query(db::table("products"))
    .columns([Column::new("sku"), Column::new("stock")])
    .json::<ProductSummary>()
    .await

// Operate on application rows already in memory.
datatables
    .collection(products)
    .columns([
        CollectionColumn::new(|product: &Product| &product.sku),
        CollectionColumn::new(|product: &Product| &product.stock),
    ])
    .json()
```

Laravel Rust extracts the `datatables: DataTables` handler parameter from the request. Define columns in client table order and use `.searchable(false)` or `.orderable(false)` to restrict operations. SQL column names come from the server configuration. Collection accessors return fields implementing `Display` and `Ord`.

The SQL paths count, filter, sort, and paginate in the database. Pass builders before pagination. Existing query constraints are retained, and a requested sort replaces existing ordering. The model path also retains the builder’s eager loading. SQLite SQL search follows SQLite's case matching rules.

The response is a `Page<T>` containing the selected model or row type. Its JSON preserves the row's serialized values. The demo renders text fields with `DataTable.render.text()`.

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
