<img src="assets/logo.svg" width="72" alt="" />

# Tyr Coach Uploader

A small Windows program that sends your [Tyr](https://www.tyrhq.com/) replays to a Tyr Coach server after each match. It lives next to the clock and needs no attention.

It is a fan project, not made or approved by Stoke Games.

## Use it

1. In Tyr, turn on **Settings > Game > Enable Replays**.
2. Install the `.msi` from [Releases](https://github.com/Misacorp/tyr-coach-uploader/releases). It needs no administrator rights.
3. Copy the invite you got from the person who runs the server. It looks like `https://server/#key`.
4. Right-click the green icon next to the clock and choose **Connect with copied invite**.

The program is **not signed yet**, so Windows shows "Windows protected your PC". You can compare the file with its `.sha256`, or check that GitHub built it from this code:

```sh
gh attestation verify Tyr-Coach-Uploader-0.2.0.msi --repo Misacorp/tyr-coach-uploader
```

## What it sends

- **Only** files that end in `.replay`, in `%LOCALAPPDATA%\Tyr\Saved\Demos`, that start like a Tyr recording and are complete. That includes the replays that are there already.
- A replay holds the names and account numbers of **all** players in the match. The program says so and asks before the first one.
- They go to the server in your invite, or to the storage which that server names for each file. Storage never gets your key. There are no statistics and no update checks.
- Your invite is kept in `%LOCALAPPDATA%\Tyr Coach\uploader.json`. **Disconnect** deletes it. Removing the program does not, so choose Disconnect first.

## For servers

A replay is known by the SHA-256 of its content. Tyr reuses file names, so they mean nothing.

| Request | Answer |
| --- | --- |
| `POST /replays/<sha256>?size=<bytes>` | 200 with an address in storage, 204 known, 404 or 405 when the server keeps files itself |
| `HEAD /replays/<sha256>` | 200 known, 404 unknown |
| `PUT /replays/<sha256>` | 201 saved, 200 known already |
| Any | 401 or 403 wrong key, 429 or 5xx try again later, other 4xx not accepted |

An address in storage looks like this. It fits a presigned upload to S3. Only the headers `if-none-match` and `x-amz-...` are sent along.

```json
{ "url": "https://bucket.example/file?signature", "headers": { "if-none-match": "*" } }
```

The program then sends the file there with `PUT`. 2xx means saved and 412 known already. After anything else it asks for a new address later. The last two requests of the table are for servers that keep files themselves.

Each request to the server has `Authorization: Bearer <key>`. Redirects are not followed. Plain HTTP works only for private IPv4 addresses and `localhost`. [`examples/receiver.rs`](examples/receiver.rs) is a tiny server for tests.

## Build it

With [Rust](https://rustup.rs/):

```sh
cargo test --lib --tests
```

On Windows with [WiX 3.14](https://github.com/wixtoolset/wix3/releases), `installer\build.ps1` makes the `.msi`. On GitHub, every change is installed, used and removed again on a clean Windows machine by [`installer/try.ps1`](installer/try.ps1).

To publish a test release, raise the version in `Cargo.toml` and push a tag such as `v0.1.0`.

Every change is searched for private things: recordings, account numbers, home folders, email addresses and secrets, in all commits and in the finished program. [`scripts/leaks.py`](scripts/leaks.py) also runs before each push after:

```sh
git config core.hooksPath .githooks
```

[MIT License](LICENSE)
