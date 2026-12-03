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

## HTML builder and buttons

```rust
use laravel_datatables::Column;
use laravel_datatables::html::{Button, Direction, HtmlBuilder};

let table = HtmlBuilder::new("products")
    .ajax("/products/data")
    .columns([
        Column::new("sku").name("products.sku").title("SKU").render_text(),
        Column::new("stock").name("products.stock").title("In stock"),
    ])
    .order_by(0, Direction::Asc)
    .page_length(25)
    .buttons([Button::reload(), Button::reset(), Button::csv("products.csv")]);
```

`Column::new(data)` sets the JSON field and defaults the SQL name to the same value. Use `.name()` for a qualified SQL name or a response alias. The same definitions can configure both the HTML builder and the SQL source. Columns also support titles, header tooltips, footers, visibility, width, CSS classes, default content, text rendering, and search, sort, export, and print flags. `Column::computed()` starts with server-side search and sorting disabled.

Render the markup with `table.table()` and serve the builder as `Json<HtmlBuilder>` for the client options. Serve `laravel_datatables::html::SCRIPT` as a JavaScript module and call its `mountDataTable(tableElement, options)` export after loading DataTables. The demo uses this setup for all three sources.

Reload retains the current page. Reset search clears the active search. CSV uses the visible, exportable columns and requests all matching rows from the active endpoint with `length=-1`, preserving search and order. The endpoint must support a full result request for server-side CSV. Native Excel, PDF, print actions, and the rest of the PHP plugin options are outside this first pass.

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

The demo renders `resources/views/users.html` with Laravel Rust’s MiniJinja engine. The handler passes the builder’s escaped table markup with `with_html()`, and the page loads DataTables JavaScript and CSS from the official CDN.

## Checks

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```
