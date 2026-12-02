# Tauri + Vue 3

This template should help get you started developing with Tauri + Vue 3 in Vite. The template uses Vue 3 `<script setup>` SFCs, check out the [script setup docs](https://v3.vuejs.org/api/sfc-script-setup.html#sfc-script-setup) to learn more.

## Recommended IDE Setup

- [VS Code](https://code.visualstudio.com/) + [Vue - Official](https://marketplace.visualstudio.com/items?itemName=Vue.volar) + [Tauri](https://marketplace.visualstudio.com/items?itemName=tauri-apps.tauri-vscode) + [rust-analyzer](https://marketplace.visualstudio.com/items?itemName=rust-lang.rust-analyzer)

### Linux build prerequisites

Tauri requires native GTK/WebKit development packages. On Ubuntu 24.04 or WSL Ubuntu, install them before running `cargo check` or `npm run tauri -- dev`:

```bash
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

## Local MCP Server

Reqly starts a local, stateless MCP Streamable HTTP server with the desktop application:

```text
http://127.0.0.1:3765/mcp
```

Generic MCP client configuration:

```json
{
  "mcpServers": {
    "reqly": {
      "type": "streamable-http",
      "url": "http://127.0.0.1:3765/mcp"
    }
  }
}
```

The server listens on `0.0.0.0`, so local clients can use `127.0.0.1` and LAN clients can use the machine's LAN IP, for example `http://192.168.1.20:3765/mcp`. The exact outer configuration key can vary by client, but the endpoint and MCP protocol are the same. Reqly must be running while a client uses the server. The MCP service can be enabled, disabled, or moved to another port from Reqly's global settings.

Available tools:

- `reqly_list_collections`: list collections and saved requests
- `reqly_list_environments`: list environment summaries and the active environment ID
- `reqly_list_environment_variables`: list public variables from the active environment or an environment ID; private variables are never returned
- `reqly_create_environment_variable`: create a public or private variable; private names and values are omitted from the result
- `reqly_update_environment_variable`: update a public variable; private variables cannot be viewed or modified
- `reqly_switch_environment`: switch the active workspace environment used by subsequent request runs
- `reqly_create_collection`: create a collection
- `reqly_create_subgroup`: create a second-level group that inherits its parent collection Pre-request script
- `reqly_create_request`: create a request with Query parameters, headers, JSON/Text/Form body, an optional Post-response script, and optional batch data
- `reqly_update_request`: update selected fields of a saved request, including its batch data
- `reqly_delete_request`: delete a saved request by its ID
- `reqly_list_script_templates`: list reusable Pre Script templates and their collection references
- `reqly_create_script_template`: create a reusable Pre Script template
- `reqly_update_script_template`: update a Pre Script template name or JavaScript
- `reqly_bind_script_template`: bind or unbind a template on a top-level collection and configure placeholder sources
- `reqly_run_request`: run a saved request with an optional `environmentId` and per-run variable overrides; without an ID it uses the active environment

On request creation or update, put `{{name}}` in `params` or `body` and pass `batchData` as a JSON array. For example, use `"params": {"id": "{{id}}"}` with `"batchData": [101, 102]`. For multiple placeholders, provide a value for every name in each row, such as `"batchData": [{"id": 101, "region": "sg"}]`. Dotted names support flat keys and nested objects. Each dataset supports up to 500 rows, and `batchData: []` clears the saved dataset. Open the saved request in Reqly's batch runner to execute these rows.

For environment-specific runs, MCP clients are instructed to call `reqly_list_environments`, switch once with `reqly_switch_environment`, and then call `reqly_run_request` without `environmentId`. Environment IDs must come from the list result and must not be guessed. Environment variables can be marked private in settings; list results completely omit private variables, including their names and values. MCP may create private variables, but private creation responses omit their names and values, and private variables cannot be updated through MCP.

The MCP server is accessible on the local network and does not currently require authentication. Use a trusted network and restrict access with the system firewall. Browser origins other than localhost are rejected. Saved requests run through Reqly's normal execution pipeline, including environment variables, Pre-request scripts, Post-response scripts, retries, and supported body types.

## Local Storage

The desktop application stores data in `reqly.db`, an embedded SQLite database in the Tauri application data directory. On the first upgraded launch, an existing `workspace.json` is imported in a transaction and copied to `workspace.pre-sqlite-backup.json`; the original JSON file is not deleted.

The UI loads collection and request summaries at startup and fetches full request details only when a request is selected. Browser-only development mode continues to use the `reqly-workspace` localStorage entry.

## Workspace Snapshots

In the desktop app, open **设置 → 数据与备份** to create a local snapshot or export an encrypted `.reqly-backup` file. Import the file on another machine, enter its password, review the contents, and confirm the restore. Reqly creates a rollback snapshot of the current workspace before restarting into the restored one.

Snapshots include collections and request details, scripts, environment variables, proxy and MCP settings, appearance, Cookies, open request tabs, and available session history. Readable local files referenced by absolute paths in Binary and Form Data fields are copied into the package and relinked after restore. Missing or unresolved attachments are listed in the restore preview.

Migration files use password-based AES-256-GCM encryption. Local snapshots and rollback snapshots are stored in the app data directory and contain the original credentials and Cookies. A backup is limited to 256 MiB of uncompressed data, including up to 128 MiB of attachment and Cookie contents.
