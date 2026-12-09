# kanpla-mcp

An unofficial, **read-only** [Model Context Protocol](https://modelcontextprotocol.io) server that lets an agent read your Kanpla canteen menu: dishes, allergens, portion sizes and nutrition.

It signs in the way the `app.kanpla.io` web app does (Firebase), then reads the same internal endpoint the app loads its menus from. Your credentials stay in the server process; the agent only sees tool results.

> **Disclaimer.** This uses an undocumented internal Kanpla API, not an official one. It can break without notice and is not endorsed by Kanpla. Use it for your own account only.

## Install

Requires a Rust toolchain (1.88 or newer).

```bash
cargo install --path .
```

## Configure

All configuration comes from environment variables, normally set in your MCP client's config.

| Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `KANPLA_FIREBASE_API_KEY` | yes | | The web app's public Firebase client key (`AIza…`). |
| `KANPLA_EMAIL` | yes | | Your Kanpla login e-mail. |
| `KANPLA_PASSWORD` | yes | | Your Kanpla password. |
| `KANPLA_MODULE_ID` | no | | Default module for `get_menu`. Not needed if your account has only one module, or only one with the `menuPreview` flow. |
| `KANPLA_BASE` | no | `https://app.kanpla.io` | The Kanpla web app origin. Must be `https`. |
| `KANPLA_LANGUAGE` | no | `en` | Language of menu text, such as `en` or `da`. |

To find the Firebase key, open `app.kanpla.io` with the browser's developer tools on the Network tab and log in. Look for the request to `identitytoolkit.googleapis.com`; the key is the `AIza…` value in its URL or its `x-goog-api-key` header.

Example client configuration:

```json
{
  "mcpServers": {
    "kanpla": {
      "command": "kanpla-mcp",
      "env": {
        "KANPLA_FIREBASE_API_KEY": "AIza...",
        "KANPLA_EMAIL": "you@example.com",
        "KANPLA_PASSWORD": "your-password"
      }
    }
  }
}
```

That file holds your password, so keep it readable only by you.

The server starts even when the configuration is incomplete. It then answers every tool call with a message saying what is missing.

## Tools

Both tools are read-only and return structured JSON.

### `list_modules`

Lists the modules of your school's Kanpla site: canteens, shops and other sections. `kind` and `flow` are Kanpla's own labels and hint at what a module holds. A `flow` of `menuPreview` is the planned daily menu; a `kind` of `mealplan` is a shop of products.

The list covers every module Kanpla sends offers for, which can include ones the app hides from you because they are meant for other year groups.

```json
{ "modules": [{ "module_id": "abc123", "name": "HQ Canteen", "kind": "flex", "flow": "menuPreview" }] }
```

### `get_menu`

| Argument | Description |
| --- | --- |
| `date` | First day, `YYYY-MM-DD`. Defaults to today in Danish time. |
| `until` | Last day, inclusive, for a range of at most 31 days. Defaults to `date`. |
| `module_id` | Module to read. Defaults to `KANPLA_MODULE_ID`, then to the account's only module, then to its only `menuPreview` module. Otherwise the call fails and lists the choices. |

```json
{
  "module": { "module_id": "abc123", "name": "HQ Canteen", "kind": "flex", "flow": "menuPreview" },
  "days": [
    {
      "date": "2026-10-16",
      "weekday": "Friday",
      "dishes": [
        {
          "name": "Fried calamares",
          "category": "Main dish",
          "description": "With sweet potato fries",
          "allergens": ["milk", "molluscs", "wheat"],
          "portion_grams": 400.0,
          "nutrition": {
            "per_100g": { "kcal": 175.0, "protein_g": 5.9, "fat_g": 10.4, "saturated_fat_g": null, "carbs_g": 14.6, "sugar_g": null, "fiber_g": 1.3, "salt_g": 0.89 },
            "per_portion": { "kcal": 700.0, "protein_g": 23.6, "fat_g": 41.6, "saturated_fat_g": null, "carbs_g": 58.4, "sugar_g": null, "fiber_g": 5.2, "salt_g": 3.6 }
          }
        }
      ]
    }
  ]
}
```

A day with no dishes means the canteen is closed or has not published a menu. A shop module lists every product on sale each day, so a long range is a long answer. `nutrition` is `null` when none was published, and `per_portion` is `null` when the portion size is unknown.

## Security

- **Read-only by construction.** The Kanpla client has no general request method, only the two queries the tools use. Ordering and payments are out of scope.
- **Secrets stay put.** The password, API key and tokens live in a type that cannot be printed, logged or serialised. Tokens are held in memory only.
- **Nothing sensitive in URLs.** The Firebase key travels in a header.
- **HTTPS only**, with redirects disabled so the session token cannot be forwarded to another host.
- **Bounded requests.** Every call has a timeout and a response size limit.
- **Curated errors.** Error messages are written by the server; raw upstream response text is never passed to the agent.
- **No `unsafe`.** It is forbidden crate-wide.

## Development

```bash
cargo test
```

```bash
cargo clippy --all-targets
```

The code is layered, each layer depending only on those below it:

| Path | Role |
| --- | --- |
| `src/tools/` | The MCP tools, one file per group. |
| `src/server.rs` | The MCP server and the state the tools share. |
| `src/kanpla/` | Firebase sign-in, the HTTP client and the wire format. |
| `src/menu.rs`, `src/date.rs` | Pure mapping from Kanpla's payload to menus. |
| `src/config.rs`, `src/secret.rs`, `src/error.rs` | Shared foundations. |

To add a tool, write a `#[tool]` method in a file under `src/tools/`; see the notes in `src/tools/mod.rs`. If it needs new data, add a query method to `src/kanpla/client.rs`.

## Acknowledgements

The API details were learned from [diarmind/kanpla-mcp](https://github.com/diarmind/kanpla-mcp) by Dmitrii Poponkin (MIT), which this project reimplements in Rust.

## License

MIT
