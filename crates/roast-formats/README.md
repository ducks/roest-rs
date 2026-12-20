# roast-formats

Artisan profiles and analytical exports for coffee roasting records.

Use artisan::Imported::from_alog for local Artisan profiles. Borrow a Record
with imported.record() for analysis or call artisan::convert to generate a
profile with an explicit temperature scale. The artisan feature is enabled
by default. Enable tables for write_tables and ndjson. The caller chooses
where to store each emitted file.
