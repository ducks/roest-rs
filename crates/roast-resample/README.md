# roast-resample

Regular sampling and smoothing.

    roest resample 2 --channel bt --step-ms 500 --max-gap-ms 2000 --smooth 3 --format csv

resample sorts timed rows, keeps the last duplicate and starts the grid
at the earliest timed row. No extrapolation. Linear interpolation requires
adjacent finite readings at most max-gap-ms apart. Nulls break a segment.
The separate mean uses a full trailing window of --smooth grid points in
one segment. Each value is marked recorded, interpolated or missing.
Use plot aliases or raw:KEY. Data stays in source units. Choose continuous
channels for interpolation. The grid is limited to one million points.
