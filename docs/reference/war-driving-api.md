# War driving requests

> **Type:** reference · **Status:** built; not released.

War driving is recording where a radio hears the Må:rse network. A Må:rse server (`maarse-server`) can receive the
measurements, publish them as open data (CC0) and keep a top list. A `maarse-host` does not answer these requests.

Facts from `maarse-host/src/wardriving/` (`api.rs` requests and limits, `store.rs` checks and storage, `hex.rs` the
grid) and `maarse-host/src/web.rs`.

Back to the [reference index](README.md) · all options: [settings.md](settings.md)

## Settings

Under **Settings** in the server dashboard, saved in `settings.txt`. The options have no effect on a `maarse-host`.

| In the dashboard | In `settings.txt` | Default | Meaning |
| --- | --- | --- | --- |
| Accept war driving uploads | `--wardriving-uploads` | off | Receive and publish. When off, every request below answers 404, except deleting one's own data. |
| War driving storage limit (MB) | `--wardriving-limit-mb <n>` | 500 | Most room for the data files (1 MB = 1,048,576 bytes). 0 leaves no room. |
| War driving publication delay (minutes) | `--wardriving-delay-min <n>` | 60 | How long after an upload others see a point. The sender sees it at once. 0 publishes at once. |
| War driving trusted proxy | `--wardriving-proxy <ip>` | none | One IP address of a reverse proxy. Only from it is `X-Forwarded-For` believed. |

**Behind a reverse proxy the trusted proxy must be set**, or everyone shares one client address and therefore one
limit (10 new contributors a day for all together). The proxy must add the client's address as the last entry of
`X-Forwarded-For`. With a chain of proxies only the last entry counts.

## Common rules

* All paths start with `/api/public/wardriving/`. No login; the dashboard's session cookie is not used.
* Bodies and answers are JSON, except the open data (CSV). Errors are `{"error":"…"}`.
* A contributor proves who it is with `Authorization: Bearer <key>`.
* Every answer, and the `OPTIONS` preflight (204), has `Access-Control-Allow-Origin: *`,
  `Access-Control-Allow-Private-Network: true`, the methods `GET, POST, PATCH, DELETE, OPTIONS` and the headers
  `Authorization, Content-Type`.
* `POST` and `PATCH` need `Content-Length` (no chunked bodies), at most 128 KB (131,072 bytes), received within
  30 seconds.
* The server speaks plain HTTP. Over the internet it belongs behind HTTPS, or keys can be read on the way.

### Limits

| Limit | Value | Answer |
| --- | --- | --- |
| Requests per client address | 120 a minute (clock minute); preflights do not count | 429 |
| New contributors per client address | 10 a day (UTC); failed attempts do not count | 429 |
| Points in a batch | 500 | 413 |
| Body size | 128 KB | 413 |
| Storage | the setting above | 507 |

A client address is the IPv4 address, or the /64 network of an IPv6 address. The counts are kept in memory, so a
restart clears the request and registration counts. There is no limit on how many points a contributor uploads.

**The body limit is reached before the point limit.** A point as in the example below takes about 420 bytes, and
about 540 with a long note, so only about 240 to 310 points fit in 128 KB (more bytes still if non-ASCII text is
written as `\u` escapes). A client must limit a batch by its size too; 200 ordinary points fit.

## Requests

| Request | Success | Failures |
| --- | --- | --- |
| `POST contributor` `{"nickname":null\|string}` | 200 `{"id":"<32 hex>","key":"<64 hex>"}` | 400, 404, 409 `nickname taken`, 429, 507 |
| `PATCH contributor` (key) `{"nickname":null\|string}` | 200 `{}` | 400, 401, 403, 404, 409, 429 |
| `POST points` (key) `{"points":[…]}` | 200 `{"accepted":["<id>"],"refused":[{"id":"<id>","reason":"…"}]}` | 400, 401, 403, 404, 413, 429, 507 |
| `DELETE mine` or `DELETE mine?trip=<id>` (key) | 200 `{"deleted":n}` | 400, 401, 429 |
| `GET mine?since=<ms>` (key) | 200, see [Own points](#own-points) | 400, 401, 404, 429 |
| `GET cells?bbox=…&radius=…[&placement=…][&antenna=…]` | 200, see [Cells](#cells) | 400, 404, 429 |
| `GET top` | 200, see [Top list](#top-list) | 404, 429 |
| `GET points.csv?month=YYYY-MM` | 200 CSV, see [Open data](#open-data) | 400, 404, 429 |

400 is a request that cannot be read, 401 a missing or unknown key, 403 a blocked contributor, 500 a server that
cannot read or write its data.

### Contributor

The `nickname` field must be present. A nickname is 3 to 20 characters: letters of any alphabet, the digits 0 to 9,
space, `-`, `_` and `.`, with no space first or last. It is unique ignoring case. `null` means anonymous.

The answer to `POST` is the only time the key is shown; the server keeps its SHA-256 hash. A lost key cannot be
recovered, and the data made with it can then only be removed by the server's admin.

### Points

```json
{"id":"<32 hex>","trip":"<32 hex>","t":1795000000000,"lat":56.123456,"lon":10.123456,"pos":"radio",
 "acc_m":8.0,"kind":"heard","node":"<32 hex>","snr":-4,"rssi":-97,
 "snr_up":-6,
 "radio":{"freq_khz":869618,"bw_hz":62500,"sf":8,"cr":5,"tx_dbm":22},
 "equipment":{"board":3,"antenna":"builtin","gain_dbi":3.0,"placement":"inside","note":""},
 "app":"android 0.5.0"}
```

| Field | Value |
| --- | --- |
| `id`, `trip` | random, 32 hex characters; `id` is what makes a repeated upload count once |
| `t` | when it was measured: whole milliseconds since 1970, UTC |
| `lat`, `lon` | degrees |
| `pos` | `radio` (the radio's GPS) or `device` |
| `acc_m` | accuracy in metres, 0 or more, or null |
| `kind` | `heard` or `silent` |
| `node`, `snr`, `rssi` | the node heard (32 hex characters), whole dB and dBm. `heard` needs `node` and `snr`; `rssi` may be null (a phone node's radio gives only the SNR). All null for `silent` |
| `snr_up` | optional, `heard` only: how well the node heard the sender (whole dB), from its answer to a scan |
| `radio` | whole numbers: `freq_khz`, `bw_hz` (up to 4294967295), `sf`, `cr` (0 to 255), `tx_dbm` |
| `equipment.board` | board number, 0 to 65535, or null |
| `equipment.antenna` | `builtin`, `stick`, `magnetic`, `outdoor` or `other` |
| `equipment.gain_dbi` | number or null |
| `equipment.placement` | `inside`, `roof`, `outside` or `on_foot` |
| `equipment.note` | free text, at most 60 characters (may be empty) |
| `app` | at most 40 characters |

Unknown fields are ignored and not stored. Each point is checked by itself; a refused one does not stop the others:

| Reason | When |
| --- | --- |
| `format` | the point does not have the shape above |
| `outside` | outside 54.4 to 58.0 N, 7.5 to 15.5 E (the limits are inside) |
| `signal` | SNR or `snr_up` outside −32 to 32 dB, or RSSI outside −150 to −1 dBm |
| `time` | more than 5 minutes ahead of the server's clock, or more than 30 days old |
| `speed` | further from the point before or after it in the same trip than 250 km/h allows; a distance of up to 100 m is never counted as a jump |

* A point whose ID the contributor has already stored is listed in `accepted` again and counted once, whatever its
  other values are now. So a batch can safely be sent again when the answer was lost.
* A refused point is listed with its ID, or with `""` when it has none that can be read. The order of `refused` is
  not the order of the batch.
* **507 (storage full) refuses the whole batch**: nothing new is stored, and the client keeps all of it. A batch of already stored points is still accepted.
* An accepted point is on the server's disk before the answer is sent.

### Deleting

`DELETE mine?trip=<id>` removes the points of one trip. `DELETE mine` removes all the contributor's points **and its
nickname**; the key keeps working, and a block stays. Any other query is answered with 400 and deletes nothing.
Deleting works when uploads are switched off and for blocked contributors. Deleted points are removed from the files
on the server; copies that others have downloaded are not.

### Own points

The caller's own points received at or after `since` (milliseconds, default 0), published or not, oldest first:

```json
{"points":[{"id":"…","trip":"…","t":1795000000000,"lat":56.123456,"…":"…","got":1795000100000,"published":false}],
 "next":1795000100001,"more":false}
```

Each point is as it was uploaded, with `got` (when the server received it) and `published`. About 5,000 come at a
time, never splitting those received in the same millisecond; ask again with `since` set to `next`, at once while
`more` is true. Blocked contributors can read their own points. When uploads are off the answer is 404.

### Cells

`bbox` is `minlon,minlat,maxlon,maxlat`; `radius` is the hexagons' corner radius, 250, 1000 or 5000 m. An empty
`placement` or `antenna` is no filter. The answer holds every cell with a matching point whose centre is inside the
area or at most one radius outside it, sorted from south to north:

```json
{"radius_m":250,"cells":[{"lat":56.1235,"lon":10.1234,"snr":-4,"points":3,"silent":1,
  "nodes":["<32 hex>"],"heard":[{"node":"<32 hex>","snr":-4,"rssi":-97,"points":2}],
  "equipment":[{"antenna":"builtin","placement":"inside","points":3}],"last":"2026-11-18"}]}
```

`points` counts all points of the cell, `silent` those of them that are silent. `snr` is the best of the heard
points, null when all are silent. `lat` and `lon` are the centre. `last` is the date (UTC) of the latest point.

`heard` has one entry for each node of `nodes`, in the same order: `snr` is the best at which that node was heard in
the cell, `rssi` the signal strength measured with that best SNR (null if the point had none; of several points with
the same SNR the strongest), `points` how many points heard it. The filters apply. Servers built before this field do
not send it; a client then knows the nodes only.

The grid is the one of the Android app (`CarMap.kt`): 110,570 m per degree of latitude, 111,320·cos(latitude) per
degree of longitude taken at the middle of each whole degree of latitude, pointed-top hexagons, rounding halves
upwards. Each degree of latitude has its own grid, so cells along a whole degree can overlap, and the centre of such
a cell can lie in the neighbouring degree.

### Top list

```json
{"month":[{"nickname":"Driver","cells":12}],"all":[{"nickname":"Driver","cells":40}],"contributors":3,"points":950}
```

`cells` is the number of different 250 m cells with at least one heard point: in `month` of points measured in the
present calendar month (UTC), in `all` of all points. Each list has at most 100 names, most cells first. Anonymous
and blocked contributors are not named; `contributors` (those with at least one point) and `points` count everyone.

### Open data

One calendar month (UTC) of measurement time, as UTF-8 CSV with CRLF line ends. The header is:

```text
date,latitude,longitude,kind,node,snr_db,rssi_dbm,freq_khz,bw_hz,sf,cr,tx_dbm,board,antenna,gain_dbi,placement,position_source,note,snr_up_db
```

* `snr_up_db` (last, so that readers of the earlier columns keep working) is empty where the point has none.
* A `silent` row means that no node that can answer a scan answered there: repeaters with older software do not
  answer. The apps send one only after two scans in a row went unanswered.
* The date, never the time of day; positions with four decimals (about 10 m); `gain_dbi` with at most two.
* No contributor, nickname, point ID, trip ID, accuracy or app version. The rows are sorted by their text, so their
  order does not show the order of a trip.
* In `note`, control characters (also line breaks) become spaces and `;` becomes `,`; a note that starts like a
  formula (`=`, `+`, `-`, `@` or their full-width forms, also after spaces) gets a `'` in front; it is quoted when
  needed.

## What is published and what it reveals

Everything measured is public, including the starting point of a trip, and free for anyone to use (CC0).

* Others see a point **one hour after the server received it** (the delay setting), in the cells, the top list and
  the open data alike, so nobody can follow a driver live. With a delay of 0 they could. The person who uploaded
  sees their own points at once with their key.
* Points of one contributor can often be grouped by their equipment, above all by an unusual note.
* With open uploads invented data cannot be prevented, only limited (the checks and limits) and removed (per
  contributor). Nor can the server check that a heard node is a repeater or an anchor; the apps must do that.

## Admin

In the dashboard's **War driving** tab, behind the admin login:

| Request | Does |
| --- | --- |
| `GET /api/wardriving/contributors` | `{"contributors":[{"id","nickname","points","blocked"}]}`, most points first |
| `POST /api/wardriving/contributor` `{"id","action"}` | `action` is `rename` (with `"nickname"`: text or null), `delete`, `block` or `unblock`; 200 `{}`, 404 unknown contributor |

The `POST` is refused from another origin. `delete` removes the contributor and its points, and its key stops
working. A block stops uploads and renaming and takes the name off the top list; the points stay on the map until
deleted. Someone blocked or deleted can register again.

## Storage

In `<data>/wardriving/`:

* `contributors.json`: ID, key hash, nickname and block mark; replaced as a whole.
* `points-YYYY-MM-DD.jsonl`: the points received that day, one per line with the contributor ID and time of receipt.
  Appended to; rewritten only to delete.

These files hold the exact times and positions and the link to the contributor: they are not for publication. At
start they are read again, and an unfinished last line (the server stopped while writing) is cut off. If
`contributors.json` is damaged, war driving answers 500 and the server log says why; nothing is changed. The
position index and map totals are kept in memory and grow with the number of points.
