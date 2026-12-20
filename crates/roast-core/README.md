# roast-core

Neutral coffee roast metadata, measurements and metrics.

Roast stores metadata and event timestamps. Sample records one measurement
row, including the sequence, elapsed milliseconds and arbitrary JSON channels.
Record::new borrows a Roast and a slice of Sample. Keep the original files and
source units with the adapter. No network, CLI or database is required.
Enable schema for JSON Schema support.
