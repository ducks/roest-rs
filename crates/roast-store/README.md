# roast-store

SQLite journal for normalized roasts and original source documents.

Open a journal with Store::open or inspect one with Store::read_only.
Writable opens automatically migrate legacy tables in a transaction.
Each change archives the previous normalized data and original bytes.
Historical revisions created before migration have only their original
bytes, available through Store::originals.

For adapter ingestion, pass a mutable Store to roast_core::source::sync.
Use Store::get with the adapter namespace and record ID, then call
Entry::documents to retrieve the original named files. The journal stores
a sorted length index and concatenated bytes. File order does not affect
deduplication. Store::save is the lower-level two-stream API.

For databases used by the roest CLI, use roest_client::dataset::Store as
the sync destination to keep ROEST records under their legacy numeric IDs.
Use one destination type consistently within a journal.
