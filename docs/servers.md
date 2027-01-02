# Running a server

To play with others now and then, you don't need any of this: choose "Open to others" in the pause menu, for your network or for the internet. You're the op, and bans and the allowlist are kept with the world.

Open to the internet, a world needs a password. The game asks the router by NAT-PMP or UPnP to pass a port (UDP) on to it, and has a link to send to friends: it opens the game on the hub's website, and goes in Add server in the downloaded one. The port outside is drawn by lot (20000 to 31999) and is in the link, so a server at home can have the usual one. This computer's own firewall has to let the world's port in too, which the menu names. If the router won't, or your provider doesn't give you an address of your own, it says so; then forward a port yourself, or run a server somewhere else.

## A dedicated server

Every [release](https://git.foxden.network/FoxDen/Brickstead/releases) has the server for Linux (x86-64) to download. Or run it from a checkout, or with Nix alone:

```sh
cargo run --release -p brickstead-server -- --world worlds/home --name "Our town"
nix run .#brickstead-server -- --world worlds/home --name "Our town"
```

| Argument | What it does |
|---|---|
| `--world DIR` | The world's folder. Without it that's `worlds/world`, or with a `--seed` other than that one's the first of `worlds/world-2` and so on that's free or has that seed |
| `--seed SEED` | A number or any word, for a new world; random if left out, and kept in `world.txt` |
| `--port 4433` | The port, **UDP**, which has to be reachable from outside your network |
| `--name NAME` | What it's called in lists |
| `--public`, `--no-public` | Whether it's in the public list |
| `--lan`, `--no-lan` | Whether games on the same network find it by themselves |
| `--accounts`, `--offline` | Whether players need an account |
| `--hub URL` | The hub that keeps accounts and the public list |
| `--metrics ADDRESS:PORT` | Serve [metrics](#metrics) there |

All but the world and seed can be set in `server.toml` in the world folder instead. It's written the first time, with everything explained.

## Keys

Players are known by a key their game makes and proves it holds, so nobody can pose as someone else, even without accounts. Servers have one too, `server-key` in the world folder, and the game notices if another server turns up in the place of one it knows.

When it starts, the server prints its address with its key, `ADDRESS:4433#KEY`. Give people that to join with (put your address in, or set `address` in `server.toml`): then their game takes no other server for yours, on their first visit either. For a public server the address will do, as the hub knows its key.

Keep `server-key` secret. If you copy a world folder to run as another server, leave it out.

## Password

Set `password` in `server.toml` to have players type it before they get in. Their game remembers it. It's never sent as it is: the game only shows that it knows it. Someone who gets it wrong 10 times has to wait up to 5 minutes, along with everybody on their network.

With the allowlist on, the password isn't asked for: those on the list get in without it, and others don't get in with it.

## Ops and commands

Make yourself an op with `ops add NAME` in the server's console. After that you can use these in the chat as well:

| Command | What it does |
|---|---|
| `/ops` | Who's an op; `add NAME` and `remove NAME` change it |
| `/allowlist` | Who's on the list; `on` lets in only those, `off` everybody, and `add NAME` and `remove NAME` change it |
| `/bans` | Who's kept out; `add NAME [WHY]`, `add IP` and `remove NAME or IP` change it, and `add-ip NAME` bans the address somebody plays from |
| `/kick NAME [WHY]` | Send somebody off |
| `/forget NAME` | Free a name for somebody else |
| `/rules NAME VALUE` | Change one of the world's rules |

The pause menu has buttons for the same, under Players and World rules. The other commands for ops are in [playing.md](playing.md#chat-commands).

All this is kept in `access.json`; edit it only while the server's stopped. Without accounts a banned player can come back with a new key, so use the allowlist to keep people out.

With accounts, the server hears from the hub when a player signs a device out or deletes their account, and sends them off at once if they're there. If the hub is away at the time, it hears of it later; what players signed in with runs out after a day at most.

## Packs

A server can add things to its world that players get as they join: see [packs.md](packs.md). Everybody who joins is sent them, so only add packs you trust to be fine for your players. Packs can have code in them, which runs on the server once an op allows it: see [mods.md](mods.md#running-one) for what it can and can't do.

A mod runs in a box that it shouldn't get out of. In case one ever does, give a server with mods you didn't write an account of its own on its computer, without a password or `sudo`, that can write to nothing but the server's folder: then that's all there is to lose. With systemd, `DynamicUser=yes` and `StateDirectory=brickstead` in the service do that, as do most containers.

## Metrics

The server can tell [Prometheus](https://prometheus.io), or anything else that reads its text format, how it's doing. It doesn't unless asked to, with `--metrics 127.0.0.1:9433` or in `server.toml`:

```toml
metrics = "127.0.0.1:9433"
```

They're at `http://127.0.0.1:9433/metrics` then, over plain HTTP and without a password. There are no names, ids, addresses or chat in them, but whoever can reach the port can read them, so keep it to your own computer or network (`0.0.0.0:9433`, or `[::]:9433`, is every network it's on). For Prometheus:

```yaml
scrape_configs:
  - job_name: brickstead
    static_configs:
      - targets: ["127.0.0.1:9433"]
```

The server doesn't send anything by OTLP. For OpenTelemetry, have a collector fetch them with its [prometheus receiver](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/receiver/prometheusreceiver), which is in the `contrib` build:

```yaml
receivers:
  prometheus:
    config:
      scrape_configs:
        - job_name: brickstead
          scrape_interval: 15s
          static_configs:
            - targets: ["127.0.0.1:9433"]
exporters:
  otlp_http:
    endpoint: https://otel.example.org
service:
  pipelines:
    metrics:
      receivers: [prometheus]
      exporters: [otlp_http]
```

| Metric | What it says |
|---|---|
| `brickstead_tick_duration_seconds` | How long ticks take, a histogram. There should be 30 a second, so each has 0.033 |
| `brickstead_ticks_late_total` | Ticks that took longer than that |
| `brickstead_tick_step_seconds_total{step}` | What they spent it on |
| `brickstead_players`, `brickstead_players_max` | Players there, and how many there may be |
| `brickstead_joins_total`, `brickstead_refusals_total{reason}` | Who got in, and who didn't: `banned`, `not_allowed` (not on the allowlist), `full`, `name` (taken, or no good), `account`, `no_hub` (accounts can't be confirmed yet), `password` (a wrong one, or none, as when a player's game first finds out it takes one), `version`, `busy` (too many joining at once, or the game took too long to let them in), `failed` (hung up, took too long, or not a game) or `other` |
| `brickstead_messages_total{direction}`, `brickstead_message_bytes_total{direction}` | What's said to players (`out`) and by them (`in`), without what the network adds |
| `brickstead_ping_seconds` | Everybody's ping once a second, a histogram |
| `brickstead_sections_loaded`, `brickstead_sections_unsaved` | Sections of the world in memory, and those changed since the last save |
| `brickstead_terrain_jobs_pending` | Pieces of land still being made |
| `brickstead_constructs{state}` | Vehicles and other loose things near players, `awake` or `asleep` |
| `brickstead_animals{kind}` | Animals (`animal`) and foes (`foe`) |
| `brickstead_save_duration_seconds` | How long the disk takes over a save, a histogram |
| `brickstead_save_failures_total`, `brickstead_last_save_timestamp_seconds` | Saves that failed, and when one last went well |
| `brickstead_build_info{version,protocol,gen_version}` | What's running |
| `process_start_time_seconds` | When it started |
| `process_resident_memory_bytes`, `process_cpu_seconds_total` | Memory and CPU time (on Linux) |

Worth looking at:

- `rate(brickstead_tick_duration_seconds_count[5m])` under 30: the world runs slower than it should.
- `histogram_quantile(0.99, rate(brickstead_tick_duration_seconds_bucket[5m]))`: how long the long ticks are.
- `time() - brickstead_last_save_timestamp_seconds` over 60: nothing's being saved. It's every 5 seconds or so.
- `time() - process_start_time_seconds`: how long it's been up.

## Joining without the menu

Natively, set `BRICKSTEAD_CONNECT=https://localhost:4433`. In the browser, open `/play?connect=https://localhost:4433&hash=<hash>`.

The hash is that of the server's certificate. The server prints it and keeps it in `cert-hash` in the world folder, and it changes every 10 days. Browsers need it for servers that aren't public. Natively, `BRICKSTEAD_CERT_HASH=<hash>` joins only if the server has that certificate. `BRICKSTEAD_KEY=<key>`, or `&key=<key>` in the browser, joins only the server with that key; for a public one that takes the place of the hash.

# Running a hub

The hub keeps the accounts, the list of public servers and the website. You only need your own if you don't want to use the one at [bricks.doridian.net](https://bricks.doridian.net).

To try it out, without a proxy:

```sh
cargo run -p brickstead-hub -- --origin http://localhost:8080 --private-servers
```

For real, put a proxy in front of it that serves `https://HOST`. Passkeys are tied to the host for good, so choose one to keep, and back up the data folder. Build the game with `BRICKSTEAD_HUB=https://HOST` to have it, and its servers, use yours unless told otherwise. With Nix it's `nix run .#brickstead-hub -- ...`.

| Argument | What it does |
|---|---|
| `--origin https://HOST` | Where people reach it (needed) |
| `--listen 127.0.0.1:8080` | Where it listens |
| `--data DIR` | The data folder (`hub`) |
| `--behind-proxy` | The proxy sets `X-Forwarded-For` |
| `--game DIR` | Serve the website and the browser game from there |
| `--cdn URL` | Have browsers get the game's large files from a CDN |
| `--private-servers` | List servers that aren't out on the internet too |
| `--own-server HOST:PORT` | List this one although its name leads to a private address here; can be given again |
| `--official KEY` | Show the server with this key (it prints it when it starts) with a checkmark, as one of yours; can be given again |
| `--mail-server HOST:PORT` | The mail relay that sends links to activate accounts and sign in |
| `--mail-from ADDRESS` | Who those mails are from: `a@example.com` or `Name <a@example.com>` |
| `--no-registration` | Making an account takes an invite |
| `--invite` | Print an invite and exit |
| `--reports DIR` | Where players' reports go (`reports` in the data folder) |
| `--issues URL`, `--issues-token FILE` | File reports as issues too |

**The website.** Run `web/build.sh` and `web/pack.sh target/site`, then give `--game target/site`. The front page is at `/`, the game at `/play` and accounts at `/account`. A CDN given with `--cdn` should fetch `/game/` and `/sounds/` from this website; if it's down, browsers get them from here.

**E-mail.** A new account has to be activated with a link sent to its owner before it can be played with, and is gone after 7 days if it isn't. So without `--mail-server` nobody can make one. The relay has to take mail from the hub without a password or encryption, so use one on the same computer or network. At a `http://localhost` origin without a relay, mails go to the log instead. Accounts from before there were addresses go on working, and their owners can add one.

**Bots.** To keep them out, have the proxy challenge browsers (with [Anubis](https://anubis.techaro.lol), say) at exactly `/register`, `/api/register` and `/account`, and at all of `/api/login/`. The game and servers need the rest of `/api/`, and can't answer a challenge.

**Invites.** Run the hub with its usual arguments and `--invite` for a link that's good for one account within 30 days. It only opens the way to the form: the account is activated by e-mail like any other. The hub can stay up meanwhile. Those who have an account sign in as ever.

**Reports.** Each is a folder; 1000 are kept at most, and 100 by one player. With `--issues https://HOST/OWNER/NAME` each is also filed as an issue in that repository on a Forgejo, with a token in `--issues-token` that has the scope `write:issue`. Reports have players' names, places and pictures in them, so use a private repository.
