# Laravel DataTables for Rust

Serve server-side DataTables responses from Laravel Rust models, SQL query builders, and in-memory collections. The Cargo package is `laravel-datatables-rust`. Import it in Rust as `laravel_datatables`.

## Cargo features

Core is always available. It provides server-side processing for models, queries, and collections, including search, ordering, pagination, and row formatting. The default build also includes three optional components.

| Feature | What it enables |
| --- | --- |
| `html` | `HtmlBuilder`, table markup, and the `DataTable` service that serves a view and its data from one route. |
| `buttons` | Server-side CSV exports and toolbar button definitions. Enable `html` too to use `HtmlBuilder::buttons`. |
| `editor` | Model-backed Editor actions, validation, and file uploads. |

Use `laravel-datatables-rust` 0.5.x with Laravel 0.5.x for scoped to-many queries and Editor action permissions. DataTables 0.4.x also supports Laravel 0.4.x. For Laravel 0.3.x, keep `laravel-datatables-rust` at 0.3.x.

Use `default-features = false` for Core alone. Add only the components your application uses. For example, this app uses Core and Editor with PostgreSQL.

```toml
[dependencies]
laravel = { package = "laravel-rust", version = "0.5.0", features = ["database-postgres"] }
laravel-datatables-rust = { version = "0.5", default-features = false, features = ["editor"] }
```

### Database drivers

Select at least one driver on your application's `laravel-rust` dependency. DataTables uses that same driver for its model queries, query builder, and Editor writes. Set `DATABASE_URL` to the connection URL at runtime.

| Database | Feature on `laravel-rust` | URL scheme |
| --- | --- | --- |
| SQLite | `database-sqlite` | `sqlite:` |
| PostgreSQL | `database-postgres` | `postgres://` |
| MySQL | `database-mysql` | `mysql://` |
| MariaDB | `database-mysql` | `mariadb://` |

## Usage

```rust
use laravel_datatables::{CollectionColumn, Column, DataTables};

// Return the models selected by the SQL query.
datatables
    .model(Product::query())
    .columns([Column::new("sku"), Column::new("stock")])
    .to_json()
    .await

// Decode SQL results into an application struct implementing FromRow and Serialize.
datatables
    .query(db::table("products"))
    .columns([Column::new("sku"), Column::new("stock")])
    .to_json::<ProductSummary>()
    .await

// Operate on application rows already in memory.
datatables
    .collection(products)
    .columns([
        CollectionColumn::new(|product: &Product| &product.sku),
        CollectionColumn::new(|product: &Product| &product.stock),
    ])
    .to_json()
```

Pass a query such as `Product::query()` to `model()`. The PHP-style `eloquent()` name remains available as an alias. [Laravel Rust model API](https://docs.rs/laravel-rust/0.5.0/laravel/model/)

Laravel Rust extracts the `datatables: DataTables` handler parameter from the request. Define columns in client table order and use `.searchable(false)` or `.orderable(false)` to restrict operations. SQL column names come from the server configuration. Collection accessors return fields implementing `Display` and `Ord`.

The SQL paths count, filter, sort, and paginate in the database. Pass builders before pagination. Existing query constraints are retained, and a requested sort replaces existing ordering. The model path also retains the builder’s eager loading. SQLite SQL search follows SQLite's case matching rules.

The response is a `Page<T>` containing the selected model or row type. Its JSON preserves the row's serialized values. The demo renders text fields with `DataTable.render.text()`.

## Server-side features

A draw can combine global search, individual column searches, and multiple sort keys. Model and query tables apply them in SQL before pagination. Collections support natural ordering of text such as `Item2` and `Item10`. The draw uses the client’s searchable and orderable flags. Server column definitions and the configured column lists can restrict them further.

As in [PHP DataTables 13.3.3](https://github.com/yajra/laravel-datatables/releases/tag/v13.3.3), collection searches treat client patterns as literal text by default. To accept Rust regular expressions on a field, use `datatables.allow_regex(["sku"]).collection(products).to_json()`. The client must also send `regex=true` for that column. For typed accessors, bind a server-defined field with `CollectionColumn::from_column(Column::new("sku"), |p: &Product| &p.sku)`. Patterns are limited to 256 bytes, each value to 4,096 bytes and all approved columns together to 1,000 match attempts per draw. Invalid patterns and exceeded limits return an error.

Use `of` when the response needs computed columns or row metadata. It accepts a model builder or a vector. The closure receives the original row.

```rust
use laravel::axum::response::Response;
use laravel_datatables::DataTables;

async fn users(datatables: DataTables) -> laravel::Result<Response> {
    datatables.of(User::query())
        .add_index_column()
        .add_column("label", |user| format!("{} ({})", user.name, user.id))
        .set_row_id("id")
        .with("source", "users")
        .to_json()
        .await
}
```

| Capability | API |
| --- | --- |
| Shape rows | `add_column_at`, `edit_column`, `remove_column`, `only`, `add_index_column` |
| Render HTML | Formatted responses escape strings by default and allow HTML in `action`. Use `raw_columns`, `merge_raw_columns`, or `escape_columns` for other fields. Mark trusted nested HTML with its exact path, such as `posts.0.title`. Marking `posts` as raw leaves its children escaped. |
| Set DataTables row metadata | `set_row_id`, `set_row_class`, their `_using` variants, `set_row_data`, `set_row_attr`, `add_row_data`, `add_row_attr` |
| Customize SQL | Call `filter_column`, `order_column`, `filter`, or `order` on `datatables.model(query)` or `datatables.query(query)`. Follow with `.format()` for models or `.format::<Product>()` for a typed SQL result to customize its output. |
| Control search and paging | Before choosing the source, call `smart`, `starts_with_search`, `set_multi_term`, `min_search_length`, `skip_auto_filter`, `skip_paging`, or `ignore_max_length`. Collections also accept `set_offset` for already-offset data. |
| Supply known counts | `set_total_records`, `set_filtered_records`, and `skip_total_records` avoid the corresponding count queries. |
| Return positional rows or read the response in Rust | Use `make(false)` or `to_array()` on the formatted table. |
| Accept a POST draw | Use `DataTables::from_http(&mut request).await?` with a Laravel HTTP request for JSON or form data. Use `from_input` for a nested input fixture in a test. |

Register `DataTablesServiceProvider` to configure application defaults through `config.section_mut::<DataTablesConfig>()`. The section includes `search`, `columns`, `max_length`, `index_column`, `error`, and `json`. Draws default to 100 rows when the length is omitted, nonpositive, or larger than the limit. Set `max_length = None` to disable the cap or `Some(n)` to change it. CSV exports include every filtered row. Formatted responses support `DATATABLES_ERROR`, extra JSON headers, and pretty printing. Use the typed response with the demo’s text renderer or Editor when a client needs original field values.

The model engine recognizes model columns automatically. A plain SQL builder continues to accept validated JS column names by default. Use `datatables.whitelist(["id", "sku"])` for a fixed allowlist. A bare entry such as `sku` also permits `products.sku`. Use a qualified entry to restrict matching to that table. Both engines exclude `password` and `remember_token` from search and ordering by default. For regex column searches against SQL, supply a database-specific `filter_column` callback.

Use `datatables.push_to_blacklist("users.email")` to keep the defaults and add a restriction. Matching is case-insensitive. A bare `email` restriction applies to all tables, while `users.email` blocks the unqualified name and leaves `contacts.email` available. SQL searches and ordering check both the alias and its selected source column. Use explicit filters and ordering callbacks for computed SQL expressions.

For joins that select `*` or several table wildcards, bare names can require one lookup of the root table on the current default connection. Use qualified names such as `users.id` and `posts.title` to avoid that lookup, especially when the builder uses another connection.

SQL draws accept `columns[i][columnControl]` for searchable fields. Text matches, numeric comparisons, null checks and dates combine with the global search. Date controls accept ISO dates and numeric PHP masks such as `d/m/Y`. A `search.value` array becomes a space-separated keyword. A nonempty `list` takes precedence. A custom `filter_column` receives the prepared pattern or comma-separated list.

On MariaDB 10.8, case-sensitive search needs an explicit character set for the bound pattern. For example, this SKU filter matches the search term anywhere in the column. MariaDB 11.4 supports the built-in case-sensitive search.

```rust
.filter_column("sku", |term| {
    let pattern = format!("%{term}%");
    db::col("sku").like_case_sensitive(db::raw!("CONVERT({pattern} USING utf8mb4)"))
})
```

The comparison baseline is [Rivervo’s 0.3.0 community port](https://github.com/rivervo/laravel-datatables/tree/v0.3.0). Its plain SQL engine requires an explicit column list. This package also supports the PHP workflow that resolves columns from JavaScript. Automatic relationship joins, SearchPanes, and Scout integration remain outside this implementation.

### To-many relations

As in [PHP Core 13.3.4](https://github.com/yajra/laravel-datatables/releases/tag/v13.3.4), a search or sort on a to-many relation returns each parent once. Register a public path, related query, foreign key, unique parent key and allowed fields on the model or query builder.

```rust
datatables.model(Product::query())
    .relation("reviews", db::table("reviews as r").filter(db::col("r.visible").eq(true)),
        "r.product_id", "products.id", [("title", "r.title")])
    .to_json().await
```

Use `reviews.title` in the request. Laravel keeps eager-load constraints private, so supply the same tenant, visibility and soft-delete conditions when registering a relation. A nested path such as `teams.roles` can use a query joined through a pivot. Qualify keys with the actual table names or aliases. Use ordinary qualified columns for existing joins that intentionally return one row per match.

Column searches and ColumnControl filters also restrict which related rows determine the order. Ascending order uses the lowest matching non-null value and descending order uses the highest. The parent key breaks ties after all requested columns. An `empty` filter includes parents with no related rows.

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

Render the markup with `table.table()` and serve the builder as `Json<HtmlBuilder>` for the client options. Register `laravel_datatables::DataTablesServiceProvider` with `Application::configure().with_providers(|providers| { providers.add(DataTablesServiceProvider); })`. The provider serves `/vendor/datatables/datatables.js`. Import its `mountDataTable(tableElement, options)` export after loading DataTables. The demo uses this setup for all three sources.

Reload retains the current page. Reset search clears the active search.

### Server-side CSV

Use `Button::csv("products.csv")` in the HTML builder and return `.respond()` from the existing table handler:

```rust
async fn products(datatables: DataTables) -> laravel::Result<laravel::axum::response::Response> {
    datatables.model(Product::query()).columns(product_columns()).respond().await
}
```

`.respond()` returns the normal JSON page. When the CSV button adds `action=csv` to the same request, the package returns a CSV attachment with all matching rows in the active order. Use `.respond::<Row>().await` for a SQL builder and `.respond()` for collections. For collection exports, build accessors with `CollectionColumn::from_column()` so the table and CSV share column definitions. `.to_json()` keeps an endpoint JSON-only.

The export uses visible, exportable columns, selects values from the serialized row by `Column::data`, and uses column titles as headers. Dotted field paths and array indices are supported. SQL exports run without page bounds or count queries. CSV is buffered in memory. Native Excel, PDF, and print are outside this implementation.

### Resolve columns from the browser

For JSON endpoints, DataTables sends the JavaScript column definitions with each request. Search and ordering use the column's `name` when set and fall back to `data`. SQL sources accept column identifiers such as `users.name`. Collection sources resolve paths against the serialized row. Pass explicit server-side columns when you need to restrict available fields or define custom behavior. A table service uses the columns from its `html()` method.

### Render from a table service

Put the query, column definitions, and HTML builder on a type implementing `DataTable`. Its `html()` builds the table and defines the columns for display, search, ordering, and export. `table()` selects both the query and engine, for example `Table::model(User::query())`. The CSV button supplies the download filename. Register `DataTablesServiceProvider` once. The handler calls `UsersDataTable::render("buttons").await`, and the package resolves the request and passes the `html()` columns to the engine. If loading the source requires awaiting a result, return `Table::deferred(async { ... })` from `table()`. A page visit renders the named view. A request containing a DataTables `draw` or `action=csv` runs the service's data response on the same route.

The service provides `datatable_table` for the rendered table markup and `datatable_options` for its browser configuration. Set the builder's AJAX URL to the view's route. See `examples/sqlite/src/buttons_demo.rs` and `examples/sqlite/resources/views/buttons.html` for the Buttons service and its dedicated view.

## Run the SQLite demo

From the repository root, run the demo with Cargo, SQLite, and OpenSSL installed.

```sh
./demo
```

The first launch seeds 100,000 users and a separate Editor table in `examples/sqlite/database/users.sqlite`. Later launches reuse the tables and preserve edits. The demo uses in-memory sessions. Press Ctrl+C to stop the server.

Open the demo and switch data sources using the links above the table:

- [Model](http://127.0.0.1:18348/?source=model) uses `/users/data`
- [Query Builder](http://127.0.0.1:18348/?source=query) uses `/users/query`
- [Collection](http://127.0.0.1:18348/?source=collection) uses `/users/collection`

Open the [Buttons Service demo](http://127.0.0.1:18348/buttons) for a server-side CSV export backed by a model query.

The demo renders `resources/views/users.html` with Laravel Rust’s MiniJinja engine. The handler passes the builder’s escaped table markup with `with_html()`, and the page loads DataTables JavaScript and CSS from the official CDN.

### Try the Editor demo

Open [Editor](http://127.0.0.1:18348/editor) after starting `./demo`. To enable editing, place your licensed DataTables 3 Editor files at `examples/sqlite/public/editor/dataTables.editor.js` and `examples/sqlite/public/editor/editor.dataTables.css`.

Implement `laravel_datatables::editor::Editor` with a model, writable columns, and Laravel validation rules. Use `create_rules()`, `edit_rules(model)`, and `remove_rules(model)` for the PHP Editor rule hooks. Use `query()` to scope which rows can be edited or removed, and authorize the endpoint through the app's middleware or the `authorize()` hook.

Register `UsersEditor::process` as a POST handler. The package validates and persists each submission in a transaction on the model's database connection. Use Laravel's web group and send the CSRF token for session-based actions. See [the demo editor](examples/sqlite/src/editor_demo.rs) for an example.

### Built-in Editor actions

| Action | Behavior |
| --- | --- |
| `create`, `edit`, `remove` | Validate and write selected rows in a single transaction. |
| Duplicate | `Button::duplicate()` opens the selected rows in Editor and submits a new `create` request. The copies get new keys and run `create_rules()`. |
| `read` | POST an `ids` array to fetch active rows by key. Each result includes `DT_RowId`. |
| `restore` | Restore soft-deleted rows after `edit_rules()` passes. |
| `forceDelete` | Permanently delete selected rows on a soft-delete editor after `remove_rules()` passes. |
| `upload` | Submit a multipart form with `action=upload`, a file named `upload`, and `uploadField`. Editor receives `upload.id` and file metadata in `files.files[id]`. |

For soft deletes, add a nullable timestamp column and set `const DELETED_AT: Option<&'static str> = Some("deleted_at");` in your `Editor` implementation. Use `Self::query()` for the application's base scope and `Self::active_query()` for the active list. The [demo’s trash view](http://127.0.0.1:18348/editor?trash=1) shows `Button::restore()` and `Button::force_delete()`.

Pass the Editor instance to the browser helper as `mountDataTable(element, options, { editor })`. Editor buttons use DataTables Select by default. Use `Button::duplicate_single()` and `Button::force_delete_single()` when exactly one row must be selected. For checkboxes, pass `selectedRows: table => ...` returning the selected row nodes.

Implement `upload_rules(field)` to enable each upload field and set its Laravel file rules. In the demo, the **Attachment** field inside Editor’s create and edit forms accepts PNG, JPEG, and PDF files up to 2 MiB. Editor uploads the file immediately. Saving the form writes its ID to `editor_users.attachment`. Reopen the row to view, replace, or clear the attachment. The default destination is the `editor` directory on the `public` storage disk. Override `UPLOAD_DISK` or `UPLOAD_DIRECTORY` to use another publicly URL-addressable location.

### Editor permissions

[PHP Editor 13.1.0](https://github.com/yajra/laravel-datatables-editor/releases/tag/v13.1.0) adds per-editor policies and per-action overrides. Checks are opt-in. Keep authentication middleware and the request-wide `authorize()` hook. The following methods belong in an `Editor` implementation that uses `Member` as its model.

```rust
fn policy() -> Option<EditorPolicy<Member>> {
    Some(EditorPolicy::<Member>::new().ability("update", |request, row| {
        Box::pin(async move {
            let actor = request.user::<User>().await?;
            Ok(actor.zip(row).is_some_and(|(user, record)| user.id == record.id).into())
        })
    }))
}

fn action_permission(action: &str) -> Option<Permission> {
    match action {
        "read" => Some(Permission::Allow),
        "remove" => Some(Permission::Deny),
        "edit" => Some(Permission::Ability("update")),
        _ => None,
    }
}
```

Import `EditorPolicy` and `Permission` from `laravel_datatables::editor`. With a policy, `read`, `edit` and `remove` use `view`, `update` and `delete`. Other actions use their own names, including `restore`, `forceDelete`, `create`, `upload` and registered custom handlers. Missing abilities deny access. Only an explicit `Permission::Ability` can fall back to a named check from `gates()` when the policy lacks that ability. Without a policy, only mapped actions are checked.

The request context carries the route's authentication guard. Create, upload and custom actions receive `None` before validation, storage or dispatch. Custom handlers authorize records they load. Row checks receive the original scoped record before changes. Return a `laravel::auth::Access` denial for an Editor error with an HTTP status, an escaped message and empty data. Denying any row rolls back the batch.

### Custom Editor actions

Register named handlers in the editor's `custom_actions()` method. For example, the demo's **Count users** button posts `action=countUsers` to `/editor`.

```rust
fn custom_actions() -> EditorActions {
    EditorActions::new().action("countUsers", Self::count_users)
}
```

Chain another `.action(name, handler)` for each additional command. Each handler can use Laravel's route extractors, including `Request`, and return its own response. Custom actions accept a URL-encoded form or JSON object with an `action` field. Rows are optional. The editor's `authorize()` hook runs before dispatch. Each handler owns its validation and any transaction it needs.

## Checks

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

The integration tests use an in-memory SQLite database by default. To run them against a server, select the demo's `postgres` or `mysql` driver feature and set `DATATABLES_TEST_DATABASE_URL` to a test database where the user can create temporary tables. MariaDB uses the demo's `mysql` feature with a `mariadb://` URL.

```sh
DATATABLES_TEST_DATABASE_URL=postgres://localhost/datatables_test \
  cargo test --locked -p datatables-sqlite-demo --no-default-features --features postgres
```

## Publishing

Open **Actions → Publish crate → Run workflow**, select `main`, and leave `sync_only` unchecked. You can also run the workflow from the repository with the GitHub CLI.

```sh
gh workflow run publish.yml --ref main
```

The workflow runs the same workspace, feature, and database checks as pull requests. For a new version, it updates `Cargo.toml` and `Cargo.lock`, verifies the package with `cargo publish --dry-run`, pushes the version commit, and publishes to crates.io.

**Sync GitHub Releases** then checks the archive against the crates.io checksum and confirms that its source commit matches the pushed commit. It tags that commit as `vX.Y.Z` and creates a [GitHub Release](https://github.com/yajra/laravel-datatables-rust/releases) with generated notes and a link to the published crate.

While the manifest is on `0.x`, the publish workflow reads all Conventional Commits since the latest published `0.x` release and applies the highest matching bump. Breaking changes advance the minor version during initial development.

| Commit | Bump | Starting from `0.1.0` |
| --- | --- | --- |
| `fix:`, `perf:`, or `revert:` | Patch | `0.1.1` |
| `feat:` | Minor | `0.2.0` |
| A breaking header such as `refactor!:` or a `BREAKING CHANGE:` footer | Minor on `0.x` | `0.2.0` |

Scopes such as `fix(editor):` work too. If the commits since the last release include only changes such as `docs:` and `ci:`, the manual run finishes after the checks. For squash merges, use a Conventional Commit as the squash commit title.

In the crate’s [Trusted Publishing settings](https://crates.io/crates/laravel-datatables-rust/settings), register the GitHub repository `yajra/laravel-datatables-rust`, workflow filename `publish.yml`, and environment `crates-io`. Only the publish job requests a short-lived crates.io token. GitHub Actions needs permission to push the version commit to `main` and create tags and releases.

### Recover missing GitHub Releases

If an upload times out, check the [crates.io index](https://index.crates.io/la/ra/laravel-datatables-rust) for the exact version first. Allow time for the index to update. If the upload failed before publication, start a new **Publish crate** run on `main`.

If the version is already published, retry the failed **Sync GitHub Releases** job. To backfill all missing releases, check `sync_only` on `main` or run the following command.

```sh
gh workflow run publish.yml --ref main -f sync_only=true
```

This skips version planning, crate authentication, and upload. It checks stable, non-yanked versions up to the manifest's major version, oldest first. Each archive must identify a clean commit in the selected `main` history. If the index still lacks the manifest version, the job warns and syncs only visible versions. Run it again once the version appears.

The sync reuses matching tags and preserves existing public releases and their notes. It stops for review before creating any tags if a tag conflicts or a matching release is a draft, is a prerelease, or has no tag.
