# roast-core

Neutral coffee roast metadata, measurements and metrics.

Roast stores metadata and event timestamps. Sample records one measurement
row, including the sequence, elapsed milliseconds and arbitrary JSON channels.
Record::new borrows a Roast and a slice of Sample. Keep the original files and
source units with the adapter. No network, CLI or database is required.
Enable schema for JSON Schema support.

## Units

Use units::Unit::Celsius.convert(100.0, Unit::Fahrenheit) for absolute
temperature. Use CelsiusPerMinute for rates. units::Units is a serializable
map of channel names to explicit unit declarations. Absent units remain
unknown. Conversions reject unknown units, incompatible dimensions and
non-finite results. Fan percentage cannot be converted to volumetric flow.
Source values stay untouched.
