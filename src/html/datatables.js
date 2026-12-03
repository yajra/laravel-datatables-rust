// Mounts DataTables with options serialized by HtmlBuilder.
export function mountDataTable(element, { buttons, ...options }) {
    if (!buttons?.length) {
        return new DataTable(element, options);
    }

    const controls = document.createElement('div');
    controls.className = 'dt-rust-buttons';
    controls.setAttribute('role', 'group');
    controls.setAttribute('aria-label', 'Table actions');

    const status = document.createElement('span');
    status.setAttribute('role', 'status');
    const table = new DataTable(element, {
        ...options,
        layout: { ...options.layout, top2Start: controls }
    });

    for (const button of buttons) {
        const control = document.createElement('button');
        control.type = 'button';
        control.textContent = button.text;
        control.addEventListener('click', async () => {
            status.textContent = '';
            switch (button.kind) {
                case 'reload':
                    table.ajax.reload(null, false);
                    break;
                case 'reset':
                    table.search('');
                    table.columns().search('');
                    table.draw();
                    break;
                case 'csv':
                    control.disabled = true;
                    status.textContent = 'Preparing CSV…';
                    try {
                        await downloadCsv(table, options, button.filename);
                        status.textContent = 'CSV downloaded.';
                    } catch (error) {
                        status.textContent = error.message;
                    } finally {
                        control.disabled = false;
                    }
                    break;
            }
        });
        controls.append(control);
    }
    controls.append(status);
    return table;
}

function addParams(query, params, prefix = '') {
    for (const [key, value] of Object.entries(params)) {
        const name = prefix ? `${prefix}[${key}]` : key;
        if (value !== null && typeof value === 'object') {
            addParams(query, value, name);
        } else if (value != null) {
            query.set(name, value);
        }
    }
}

async function downloadCsv(table, options, filename) {
    let rows;
    if (options.serverSide) {
        const params = table.ajax.params();
        if (!params) {
            throw new Error('Wait for the table to load before exporting.');
        }
        const url = new URL(table.ajax.url(), document.baseURI);
        addParams(url.searchParams, { ...params, start: 0, length: -1 });
        const response = await fetch(url, { headers: { Accept: 'application/json' } });
        if (!response.ok) {
            throw new Error('CSV export failed. Try again.');
        }
        const result = await response.json();
        if (!Array.isArray(result.data) || result.data.length !== result.recordsFiltered) {
            throw new Error('The server did not return all filtered rows.');
        }
        rows = result.data;
    } else {
        rows = table.rows({ search: 'applied', order: 'applied' }).data().toArray();
    }

    const columns = options.columns
        .map((column, index) => ({ column, index }))
        .filter(({ column, index }) => column.exportable && table.column(index).visible());
    if (!columns.length) {
        throw new Error('There are no visible columns to export.');
    }

    const headers = columns.map(({ index }) => table.column(index).header().textContent.trim());
    const getters = columns.map(({ column }) => DataTable.util.get(column.data));
    const csv = [
        headers.map(csvField).join(','),
        ...rows.map(row => getters.map(get => csvField(get(row))).join(','))
    ].join('\r\n');
    const url = URL.createObjectURL(new Blob(['\uFEFF', csv, '\r\n'], { type: 'text/csv;charset=utf-8' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = filename;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function csvField(value) {
    let text = String(value ?? '');
    // Keep spreadsheet applications from interpreting text cells as formulas.
    if (typeof value === 'string' && /^(?:\s*[=+\-@＝＋－＠]|[\t\r\n])/u.test(text)) {
        text = "'" + text;
    }
    return '"' + text.replaceAll('"', '""') + '"';
}
