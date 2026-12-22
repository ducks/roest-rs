# roast-plot

Offline SVG comparison plots for roast telemetry.

Pass borrowed roast_core::Record values and channel names to render.
Use render_with_units with a Units map for each record to label explicit
units and reject mixed scales. Convert values before overlaying different
scales. Unknown scales are displayed in source units.

The first record supplies phase durations and event markers. The time axis
uses elapsed seconds. Missing values and reversed time break the trace.
Use bt, et, drum, inlet, target, power, fan, airflow, rpm, pressure, ror,
crack or a numeric raw channel prefixed with raw:.
