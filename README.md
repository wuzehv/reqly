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

## System tray

Closing the main window keeps Reqly, the capture listener and MCP running in the background. Click the tray icon to bring the window back on Windows or macOS. The tray menu also offers **显示主窗口** and **退出 Reqly**. On Linux, use the tray menu to restore the window.

For a manual installation, choose **退出 Reqly** before replacing the application. The in-app updater handles exiting or restarting automatically.

## Release notes

Add short bullet points under `## 未发布` in [CHANGELOG.md](CHANGELOG.md) and commit them with the related changes. Running `npm version patch` (or `minor` / `major`) moves those notes to the new `## vX.Y.Z` section and includes the changelog and Rust version files in the version commit. With `--no-git-tag-version`, commit the changed files and tag the release yourself.

The tag workflow publishes only the matching section to GitHub Releases and the updater's `latest.json`. With no matching notes, GitHub generates the release description and the updater shows the version number. **设置 → 关于与更新 → 变更日志** shows the three most recent released sections. Use plain text and bullets so the notes also read well in the desktop client.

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

### Capture proxy tools

Use `http://127.0.0.1:3765/mcp` on the desktop running Reqly, adjusting the port if configured. The following tools are advertised and callable over loopback. They work with the capture page closed.

| Tool | Usage |
| --- | --- |
| `reqly_proxy_status` | Inspect listener, active profile, system proxy state, HTTPS mode and capture count. |
| `reqly_proxy_start` | Start listening with an optional `profileId`. Omitting the ID preserves a running listener or chooses the first valid profile, with direct mode as fallback. |
| `reqly_proxy_stop` | Stop listening and clear the system proxy if it still points to Reqly. Captures remain in memory. |
| `reqly_proxy_switch_profile` | Switch the running listener to `profileId`. |
| `reqly_proxy_list_profiles` | Look up exact `profileId` values and the active ID. |
| `reqly_proxy_get_profile` | Read a profile's name and rule text by `profileId`. |
| `reqly_proxy_create_profile` | Save `name` and optional `rules`. Returns the new `profileId`. |
| `reqly_proxy_update_profile` | Pass `profileId` and `name`, `rules`, or both. Rules replace the entire text. An empty string clears rules. Active changes apply immediately. |
| `reqly_proxy_delete_profile` | Delete `profileId`. Removing the active profile leaves the listener running in direct mode. |
| `reqly_proxy_preview_route` | Pass `url` with either `profileId` or draft `rules`. Omit both to use the active profile. Returns the matching line and target without sending a request. |
| `reqly_proxy_list_captures` | Query the last 500 in-memory captures, newest completion first. Pass `nextCursor` as `cursor` with the same filters for the next page. |
| `reqly_proxy_get_capture` | Pass a `captureId` from the list to read request and response details. |

For example, preview `{"url":"https://api.example.test/orders/1","rules":"https://api.example.test/orders http://localhost:3000/orders"}` before saving a profile. Each rule occupies one line. Use two HTTP(S) URLs or a domain and an IP address separated by whitespace.

Capture filters combine `keyword` (URL), `host`, `method`, `status`, `profileId`, `matchedOnly`, `errorsOnly`, `minDurationMs` and `since` (Unix milliseconds). `limit` defaults to 20 and accepts 1–100. Start a new query if a cursor has expired. Capture results mask common credential fields and saved private environment values. Body previews omit binary data, unsupported formats and bodies over 64 KiB.

## Mobile root certificate

Start the capture listener, connect the phone and computer to the same local network, then choose **抓包 → 手机扫码**. Select the computer's address on that network if multiple addresses are listed. The QR code and copyable URL use the active listener port. The dialog also shows the SHA-256 fingerprint of the public root certificate.

- **iPhone and iPad** — Select **iOS / iPadOS** before scanning. Open the `.mobileconfig` link in Safari. Install the Reqly profile under **Settings → Profile Downloaded**. Then open **Settings → General → About → Certificate Trust Settings** and enable trust for **Reqly Local Debug CA**.
- **Android** — Select **Android** before scanning. Download `reqly-ca.crt`, search for **Install a certificate** in Settings, and choose **CA certificate** to install the file.

The download contains the current listener's public CA certificate. Its private key stays on the computer.

If a legacy CA has no organization name, choose **更新根证书** in the QR dialog. Windows and macOS prompt for authorization to install the replacement. Reqly then restarts the listener on the same port and refreshes the QR code. Scan the new code and install the certificate on each mobile device. If authorization is canceled, the old CA and running listener remain active.

## Local Storage

The desktop application stores data in `reqly.db`, an embedded SQLite database in the Tauri application data directory. On the first upgraded launch, an existing `workspace.json` is imported in a transaction and copied to `workspace.pre-sqlite-backup.json`; the original JSON file is not deleted.

The UI loads collection and request summaries at startup and fetches full request details only when a request is selected. Browser-only development mode continues to use the `reqly-workspace` localStorage entry.

## GitHub Sync

In the desktop app, open **设置 → GitHub 同步**. Click **获取令牌** to open [GitHub's fine-grained token form](https://github.com/settings/personal-access-tokens/new). Under **Repository access**, select only the intended private repository. Grant **Contents → Read and write**, generate the token, and copy it into Reqly. Enter `owner/repository` and the branch. **测试连接** checks read access and the branch. GitHub checks write permissions when you publish.

1. On the first device, choose a sync password of at least 16 characters and select **预览同步**. Review uploads and deletions, then select **确认同步**. For an empty repository Reqly creates an initial README before publishing the workspace.
2. On another device, use the same repository, branch, and sync password. Each device can have its own GitHub token. Review the merged changes before confirming.
3. Repeat the manual sync on each device to exchange changes. Concurrent edits to the same object require choosing the local or remote version. Changes to the branch or local data after preview require a new preview.

After a successful connection test or preview, Reqly remembers the repository and branch locally and protects the token and derived encryption key with Windows DPAPI, macOS Keychain, or Linux Secret Service. Credentials are scoped to that repository and branch and excluded from sync and backups. Leave the saved fields blank to reuse them. To replace an expired token, enter a new token and test the connection. **清除本机凭据** removes the saved token and key for the selected repository and branch.

Reqly stores encrypted JSON files under `reqly/`, with one file per request, collection, subgroup, environment, script template, or capture profile. The encrypted manifest tracks the contents. Leave this directory under Reqly's control. The password derives the encryption key locally. Keep the password available for other devices.

Sync includes public environment variables and request data including scripts and batch data. **同步私密变量** is off by default. Enable it on each device that should exchange private variables. The preference is local to the repository and branch. Private variables are encrypted separately per environment using a dedicated derived key. Conflicts are resolved per environment. Turning the option off preserves existing local and remote private variables. Clients must support sync format v2 to read a repository containing private variable files.

Cookie jars, literal Cookie/Authorization/Proxy-Authorization/X-API-Key header values, attachment files and paths, history, and local device settings stay on the device. Other values in URLs, headers, request bodies, and scripts are included in the encrypted payload. Re-select local files on each device. Use a workspace snapshot for a complete local backup.

## Workspace Snapshots

In the desktop app, open **设置 → 数据与备份** to create a local snapshot or export an encrypted `.reqly-backup` file. Import the file on another machine, enter its password, review the contents, and confirm the restore. Reqly creates a rollback snapshot of the current workspace before restarting into the restored one.

Snapshots include collections and request details, scripts, environment variables, proxy and MCP settings, appearance, Cookies, open request tabs, and available session history. Readable local files referenced by absolute paths in Binary and Form Data fields are copied into the package and relinked after restore. Missing or unresolved attachments are listed in the restore preview.

Migration files use password-based AES-256-GCM encryption. Local snapshots and rollback snapshots are stored in the app data directory and contain the original credentials and Cookies. A backup is limited to 256 MiB of uncompressed data, including up to 128 MiB of attachment and Cookie contents.
