# roast-quality

Telemetry quality checks.

    roest telemetry-quality 2 --channel bt --gap-ms 2000 --spike 8

inspect checks one channel in source order. Use plot aliases or raw:KEY.
Rows are zero based. Missing readings, missing times, repeated timestamps,
backward steps and gaps longer than the threshold are flagged individually.
Optional --min and --max are inclusive source-unit limits. A spike is an
isolated reversal at least --spike away from both neighbors. Breaks and
missing values interrupt that test. Findings are candidates for review.
Use --format json or csv for the full list.
