# roest-client

Read-only ROEST API client, capture replay and SQLite storage.

Use Api for read-only requests and Capture for replay, original bytes and
normalized data. Capture::record borrows a roast_core::Record. Enable sqlite
for Store, analysis for curve comparisons, artisan for profile conversion
or formats for extended exports. Credentials and raw captures are private.

## Source adapters

Use source::Source on Api or source::Replay with a RoastQuery. Discovery
returns summaries, pagination status and original listing bytes. Pass only
selected summaries to source::sync and a Destination. The same interface
works with roast_formats::artisan::Profiles and an explicit list of files.
The destination receives a source namespace, a borrowed record and original
files. Keep original pages private because they can contain unrelated logs.

With sqlite enabled, pass a mutable dataset::Store to source::sync to
share the CLI cache. Other adapters use separate namespaces in that file.
Use Store::journal_mut to read those entries. A plain roast_store::Store
uses namespaced keys for every adapter including ROEST.
