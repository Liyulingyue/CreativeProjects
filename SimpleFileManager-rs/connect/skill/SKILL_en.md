---
name: sfm-netdisk
description: Access a SimpleFileManager netdisk over plain HTTP (a file cabinet you read and write like a network folder). Use it when the user wants to upload or download files, list or tidy remote directories, find remote files by name or by content, read the text of remote documents (PDF/Word/Excel/PPT), download a directory as a zip, or edit text stored remotely. Trigger words: netdisk, SimpleFileManager, sfm, upload to netdisk, remote file, storage root.
---

# SimpleFileManager Netdisk (plain HTTP)

A netdisk reached over HTTP: paths form a directory tree, every operation is an HTTP call. No SDK, nothing to install.

## Address and key

Both live in `config.json` (next to this file). Environment variables override them:

- `config.json` → `base_url`: the netdisk address, e.g. `http://your-netdisk-host:port`
- `config.json` → `api_key`: the key, e.g. `sfm_...`
- `SFM_BASE_URL` / `SFM_API_KEY` take precedence over the file

Every request carries one header, either form:

```
Authorization: Bearer sfm_...
X-API-Key: sfm_...
```

**Never put the key in a URL query parameter** — it lands in access logs.

## Path rules

- Every path is absolute and relative to the storage root `"/"`: `/docs/report.pdf`.
- Chinese characters and spaces need URL encoding (`encodeURIComponent` / `urllib.parse.quote`).
- `scripts/sfm.py` and `scripts/sfm.sh` do the encoding for you — write Chinese paths as they are.

## Preferred: the command line client

`scripts/sfm.py` uses only the Python standard library. `scripts/sfm.sh` is a Git Bash wrapper that works around the MSYS path conversion described below.

```bash
cd scripts

# ---- read ----
bash sfm.sh browse /                  # list a directory
bash sfm.sh tree / --depth 3          # directory tree
bash sfm.sh info "/docs/report.pdf"    # size / mtime / mime
bash sfm.sh get "/notes.md"           # text content to stdout, no JSON wrapper
bash sfm.sh content "/notes.md"       # text content as JSON (has hash; --offset --limit to page)
bash sfm.sh preview "/report.docx"    # extract document text (PDF/Word/Excel/PPT)
bash sfm.sh units "/notes.md"         # how the file is split into pieces (markdown by section)
bash sfm.sh unit "/notes.md" 2        # read piece 2
bash sfm.sh search "report"           # find by file name
bash sfm.sh search-content "beef"     # find by content (needs the server's index)

# ---- write text (the server edits it directly; no download-then-upload) ----
bash sfm.sh append "/health/diet.md" --text "## A new section"   # append at the end
bash sfm.sh write "/notes.md" --text "whole new content"           # replace the whole file
bash sfm.sh patch "/notes.md" --offset 10 --length 5 --text "XY"  # replace a range (chars)
bash sfm.sh set-unit "/notes.md" 2 --text "new body"              # replace one section
bash sfm.sh append-unit "/notes.md" 2 --text "appended"           # append to one section

# ---- files ----
bash sfm.sh download "/report.pdf" ./report.pdf
bash sfm.sh zip "/docs" ./docs.zip          # download a whole directory as a zip
bash sfm.sh upload ./report.pdf "/inbox"   # upload (several local files allowed)
bash sfm.sh mkdir / "new folder"
bash sfm.sh move "/a.pdf" "/b/a.pdf"        # move / rename
bash sfm.sh copy "/a.pdf" "/b/a.pdf"
bash sfm.sh rm "/a.pdf"                     # delete (goes to the trash)
bash sfm.sh rm "/a.pdf" --permanent         # delete for good (needs the key to be allowed permanent delete by an admin, else 403)
bash sfm.sh versions "/health/diet.md"      # version history
bash sfm.sh restore 3 --path "/health/diet.md"   # roll back to version 3
```

Without bash, call `python scripts/sfm.py <command> ...` directly — but see the MSYS note below about remote paths.

## The Windows / Git Bash trap (measured, read this)

MSYS converts any argument that starts with `/` into a Windows path:

- `python sfm.py browse /` → the server receives `/C:/Program Files/Git` → "path not found".
- `curl -d '{"name":"测试目录"}'` → the argument is transcoded to the ANSI code page → the server reports `invalid unicode code point`.

Workarounds:

1. **Prefer `bash sfm.sh ...`** — the wrapper already sets `MSYS_NO_PATHCONV=1` and converts local file paths back with `cygpath -w`.
2. With raw curl, **write the JSON body to a file** and pass it with `--data-binary @file`; percent-encode non-ASCII in the query string first.
3. Before calling `python sfm.py` directly, run `export MSYS_NO_PATHCONV=1`.

## The full HTTP interface

### Read

| What | Request |
| --- | --- |
| List a directory | `GET /api/fs/browse?path=/docs` |
| Directory tree | `GET /api/fs/tree?path=/&depth=2` |
| File info | `GET /api/fs/info?path=/report.pdf` |
| Read text content | `GET /api/fs/content?path=/notes.md&offset=0&limit=50000` |
| How the file is split | `GET /api/fs/units?path=/notes.md` |
| Read one piece | `GET /api/fs/unit?path=/notes.md&id=2` |
| Extract document text | `GET /api/fs/preview?path=/report.docx` |
| Download a file | `GET /api/fs/download?path=/report.pdf` |
| Download a directory as a zip | `GET /api/fs/download-zip?path=/docs` |
| Version history | `GET /api/fs/versions?path=/notes.md` |
| The trash | `GET /api/fs/trash` |
| Find by file name | `GET /api/search/query?q=term` |
| Full-text search | `POST /api/search/hybrid?q=term&mode=keyword&top_k=12` |

### Write

| What | Request |
| --- | --- |
| Replace a whole text file | `PUT /api/fs/content?path=/notes.md {"text":"…"}` |
| Replace a range (offset/length in characters) | `PATCH /api/fs/content?path=/notes.md&offset=0&length=5 {"text":"…"}` |
| Append at the end | `POST /api/fs/content/append?path=/notes.md {"text":"…"}` |
| Replace one section | `PUT /api/fs/unit?path=/notes.md&id=2 {"text":"…"}` |
| Append to one section | `POST /api/fs/unit?path=/notes.md&id=2 {"text":"…"}` |
| Restore a historical version | `POST /api/fs/versions/{id}/restore?path=/notes.md` |
| Upload a file | `POST /api/fs/upload?path=/ (multipart, field name `files`)` |
| Create a folder | `POST /api/fs/create_folder {"path":"/","name":"new"}` |
| Move or rename | `POST /api/fs/move {"src":"/a.pdf","dest":"/b/a.pdf"}` |
| Copy | `POST /api/fs/copy {"src":"/a.pdf","dest":"/b/a.pdf","overwrite":"never"}` |
| Delete (trash by default) | `POST /api/fs/delete {"path":"/a.pdf","permanent":false}` |

## Rules for editing text (measured; these were bugs)

- **Offsets count characters, not bytes.** One Chinese character is one character.
- **Only text files can be edited.** Images, PDFs and Word files are read and written whole.
- **Written content must be valid UTF-8**, otherwise the server refuses it (400).
- **Read first, then send the hash you got back** (`if_match`). If somebody else changed the file in the meantime, the server returns 409 and writes nothing.

### Two hard rules for editing one section

**1. `if_match` needs that section's own hash, not the file's.**

`GET /api/fs/units` returns two kinds of hash:

```json
{
  "hash": "cd59dec8…",              ← the whole file's hash
  "units": [
    { "id": 1, "hash": "020ec8c9…" }, ← each section's own hash
    { "id": 2, "hash": "fdb0298e…" }
  ]
}
```

To edit section 2, send `units[1].hash` (or `unit.hash` from `GET /api/fs/unit`).

**The wrong hash does not mean "no conflict detected" — it means 409 forever:**

```
sending the file's hash  → 409 "this section was changed after you read it. You have cd59dec8…, it is now fdb0298e…"
sending the section hash → 200
```

The error message points you the wrong way — it says somebody changed it, not that you picked the wrong hash. Reading again returns the same hash, so you loop.

**2. `text` is the section body, without the heading line.**

`PUT /api/fs/unit` takes only the body. Passing the whole section (with `## Heading`) writes the heading into the body, and the server parses it back with the heading duplicated:

```
right: {"text":"new body"}             → body changed, heading untouched
wrong: {"text":"## Heading\nnew body"} → the file ends up with two "## Heading" lines
```

Correct approach: `GET /api/fs/unit` returns `text` (with the heading) and `body` (without it). Edit `body` and send that.

### Appending to a section

`POST /api/fs/unit` appends directly to the end of the body and **adds no separator**. Include the newline yourself if you want one.

### Conditional writes, measured

```
GET /api/fs/unit?path=/notes.md&id=2
→ {"body":"body one", "text":"## First\nbody one",
   "unit":{...,"hash":"b9fb25c3..."}, "hash":"34129e22..."}

PUT /api/fs/unit?path=/notes.md&id=2  {"text":"new body","if_match":"b9fb25c3..."}
→ 200 {"chars":30,"hash":"ea84e4e9..."}

# sending the same old hash again → 409
{"detail":"this section was changed after you read it. You have b9fb25c3..., it is now 3734ebc5.... Read it again."}
```

Writing without a hash works too — it just becomes last-write-wins.

## Two things about content search

1. **Parameters must go in the URL.** In the body they are ignored and the search always comes back empty
   (the body form returns `{"items":[],"query":"","total":0}`).
2. **It uses the server's content index.** If no index has been built, nothing matches. Only an
   administrator can build it (`POST /api/settings/auto_index/run` needs admin scope; an ordinary key gets 403).

```bash
# parameters on the URL
curl -X POST -H "X-API-Key: sfm_xxx" \
  "http://your-netdisk-host:port/api/search/hybrid?q=%E7%89%9B%E8%82%89&mode=keyword&top_k=12"
```

`mode=keyword` uses the full-text index. `mode=hybrid` also wants a vector service; without an
embedding configured it returns `semantic_error: "semantic search is not running, no vector service is configured"`,
but the keyword part still works.

## Picking the right call for an edit

**The server edits text directly — there is no need to download, edit and upload again.**

| What you want | Which call | How much you send |
| --- | --- | --- |
| Add something at the end of a file | `append` | just the new text |
| Change one spot in the middle | `patch --offset --length` | just the changed characters |
| Change one section | `units` to find the id → `set-unit` | just that section's body |
| Add to the end of one section | `append-unit` | just the new text |
| Replace everything | `write` | the whole file |
| Change a binary (PDF, image) | upload the whole file | the whole file |

**Every write leaves a version snapshot automatically**, and the note records which kind of write it was
("rewritten wholesale by the API", "a section appended by the API", "piece 16 changed by the API").

## Same-name conflicts: never / replace / rename

The server **does not overwrite by default**. `upload` and `copy` take an `overwrite` parameter with three values:

| Value | Behaviour |
| --- | --- |
| `never` (default) | refuse, return **409** "X already exists", with the existing file's name/size/modified |
| `replace` | overwrite. The old file is snapshotted first (reversible); a directory cannot be replaced by a file (409) |
| `rename` | pick a free name (`diet(1).md`), do not overwrite |

`move` has **no** overwrite parameter: an existing destination is always a 409.

## Getting out of a mess: version history and the trash

A bad edit has a way back:

```bash
bash sfm.sh versions "/health/diet.md"     # snapshots with id, size and note
bash sfm.sh restore 3 --path "/health/diet.md"   # roll back
```

So does a bad delete: `rm` goes to the trash by default, `GET /api/fs/trash` lists the entries (with the
original path and the time), and `POST /api/fs/trash/{entry_id}/restore` puts a file back.

**Measured: `restore` fully recovers a mangled text file.** Passing a body that included the heading to
`set-unit` once duplicated a heading; `restore` brought the file back clean in one command.

## Measured behaviour

- **Upload**: the field name must be `files`; if the target directory does not exist you get "target is not a directory" and **it is not created for you** — call `create_folder` first.
- **Chinese file names on upload**: write a plain `filename="报告.txt"` in the multipart header (raw UTF-8 bytes). The server does not understand RFC 5987's `filename*=UTF-8''` and silently returns `{"count":0,"uploaded":[]}`.
- **`move` is also a rename** (change the name in `dest`).
- **`copy` with `overwrite:"never"`** returns "target already exists" (409) when the destination is there.
- **`delete` with `permanent:false`** goes to the trash, and the returned `path` is the trash entry id (e.g. `20261222-081106-af9ba2`); `permanent:true` deletes for good and cannot be undone — and a key is not allowed it (403) unless an admin turned on "allow permanent delete" for that key.
- **`content` pages** with `offset`/`limit`; `next_offset` is the start of the next page, `total_chars` the total length; **the response carries `hash`**.
- **`preview` works on plain text too**, returning `kind: "text"`; for documents it returns `kind: "document"` with the text in `content`.
- **`search/query` is a case-insensitive substring match on file names**; directories match too.
- **`browse` returns `disk`** (total / used / free) and `thumbnail_token`.

## Error handling

| Status | Meaning | What to do |
| --- | --- | --- |
| 401 | key is invalid | get another key; do not retry |
| 403 | not permitted (this key cannot do this) | **stop retrying**; tell the user it needs a different or more powerful key |
| 404 | path does not exist | `browse`/`tree` to find the real path; do not guess |
| 409 | conflict: name exists, or the `if_match` hash is stale | read it again, then write |
| 400 | malformed body (often Chinese transcoded to ANSI, or not UTF-8) | pass the body with `--data-binary @file` |

## Notes

- Deleting and overwriting really do touch the user's remote data. Browse first to confirm the target before a bulk operation.
- Confirm the target before using `permanent:true` — that one skips the trash; without the admin permission it answers 403 and deletes nothing.
- **Use a temporary file when testing a new call; do not try it on the user's real archive.** A mistake is
  recoverable with `restore`, but it leaves a trail of snapshots.
